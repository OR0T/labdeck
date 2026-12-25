//! A small tree of an XML part: local element names, attributes under their written names, and
//! text in its place among the elements. No DOCTYPE, no entities but XML's own five.

use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};

use super::budget::Memory;
use super::Refused;

pub const DEPTH_MAX: usize = 200;
/// Bytes of an attribute that are kept. Nothing that is read is longer, and what is looked up or
/// copied for each paragraph stays short.
const ATTR_MAX: usize = 2048;
/// What an element and an attribute take beside their text: a place in a list that may hold twice
/// what is in it while it grows, and the least the allocator gives for each string.
const NODE_BYTES: usize = 2 * std::mem::size_of::<Node>() + 32;
const ATTR_BYTES: usize = 2 * std::mem::size_of::<(String, String)>() + 2 * 32;

#[derive(Debug, Default)]
pub struct Node {
    /// The element's local name; "#" for a piece of text.
    pub name: String,
    attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
    pub text: String,
}

impl Node {
    /// The attribute written `key`, else the one whose local name is `key`.
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .or_else(|| self.attrs.iter().find(|(k, _)| !key.contains(':') && k.split_once(':').is_some_and(|(_, l)| l == key)))
            .map(|(_, v)| v.as_str())
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        self.attr(key)?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
    }

    /// An attribute that switches something on: present and not "0", "false" or "none".
    pub fn on(&self, key: &str) -> bool {
        self.attr(key).is_some_and(|v| !matches!(v, "0" | "false" | "none" | "off"))
    }

    pub fn elements(&self) -> impl Iterator<Item = &Node> {
        self.kids.iter().filter(|k| k.name != "#")
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }

    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |k| k.name == name)
    }

    pub fn path(&self, names: &[&str]) -> Option<&Node> {
        names.iter().try_fold(self, |node, name| node.child(name))
    }

    /// The first element of this name anywhere below.
    pub fn find(&self, name: &str) -> Option<&Node> {
        self.elements().find_map(|k| if k.name == name { Some(k) } else { k.find(name) })
    }

    /// All the text below, in order.
    pub fn all_text(&self) -> String {
        let mut out = String::new();
        self.gather(&mut out);
        out
    }

    fn gather(&self, out: &mut String) {
        out.push_str(&self.text);
        for kid in &self.kids {
            kid.gather(out);
        }
    }
}

/// Reads one part. All it builds is held in `memory`, which the parts of a file share.
pub fn parse(bytes: &[u8], memory: &mut Memory) -> Result<Node, Refused> {
    let text = std::str::from_utf8(bytes).map_err(|_| Refused::Broken)?;
    let mut reader = Reader::from_str(text.strip_prefix('\u{feff}').unwrap_or(text));
    let mut stack = vec![Node::default()];
    loop {
        memory.step(1)?;
        match reader.read_event().map_err(|_| Refused::Broken)? {
            Event::DocType(_) => return Err(Refused::Broken),
            Event::Start(e) => {
                if stack.len() > DEPTH_MAX {
                    return Err(Refused::Broken);
                }
                stack.push(element(&e, memory)?);
            }
            Event::Empty(e) => {
                let node = element(&e, memory)?;
                push(&mut stack, node)?;
            }
            Event::End(_) => {
                let node = stack.pop().ok_or(Refused::Broken)?;
                memory.step(node.kids.len())?;
                push(&mut stack, finish(node))?;
            }
            Event::Text(e) => add_text(&mut stack, &e.xml10_content(), memory)?,
            Event::CData(e) => add_text(&mut stack, &e.xml10_content(), memory)?,
            Event::GeneralRef(e) => {
                let c = match e.resolve_char_ref() {
                    Ok(Some(c)) => c,
                    _ => match e.xml10_content().as_ref() {
                        "lt" => '<',
                        "gt" => '>',
                        "amp" => '&',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(Refused::Broken),
                    },
                };
                add_text(&mut stack, c.encode_utf8(&mut [0; 4]), memory)?;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(Refused::Broken);
    }
    stack.pop().and_then(|root| root.kids.into_iter().find(|k| k.name != "#")).ok_or(Refused::Broken)
}

fn element(e: &quick_xml::events::BytesStart<'_>, memory: &mut Memory) -> Result<Node, Refused> {
    let name = e.local_name().as_ref().to_string();
    memory.hold(NODE_BYTES + name.len())?;
    let mut attrs = Vec::new();
    for a in e.attributes().with_checks(false) {
        let a = a.map_err(|_| Refused::Broken)?;
        let value = a.normalized_value(XmlVersion::Implicit1_0).map_err(|_| Refused::Broken)?;
        if attrs.len() < 64 {
            let kept = value.get(..value.floor_char_boundary(ATTR_MAX)).unwrap_or("");
            memory.hold(ATTR_BYTES + a.key.as_ref().len() + kept.len())?;
            attrs.push((a.key.as_ref().to_string(), kept.to_string()));
        }
    }
    attrs.shrink_to_fit();
    Ok(Node { name, attrs, ..Node::default() })
}

fn push(stack: &mut [Node], node: Node) -> Result<(), Refused> {
    stack.last_mut().ok_or(Refused::Broken)?.kids.push(node);
    Ok(())
}

fn add_text(stack: &mut [Node], text: &str, memory: &mut Memory) -> Result<(), Refused> {
    let top = stack.last_mut().ok_or(Refused::Broken)?;
    if let Some(last) = top.kids.last_mut().filter(|k| k.name == "#") {
        memory.hold(2 * text.len())?;
        last.text.push_str(text);
        return Ok(());
    }
    memory.hold(NODE_BYTES + 32 + text.len())?;
    top.kids.push(Node { name: "#".into(), text: text.to_string(), ..Node::default() });
    Ok(())
}

/// What an element is once closed: the blank text between elements goes, and Word's "two ways
/// of saying it" (mc:AlternateContent) becomes its fallback, which any reader can draw.
fn finish(mut node: Node) -> Node {
    if node.name != "t" && node.name != "instrText" && node.kids.iter().any(|k| k.name != "#") {
        node.kids.retain(|k| k.name != "#" || !k.text.trim().is_empty());
    }
    if node.kids.iter().any(|k| k.name == "AlternateContent") {
        node.kids = node
            .kids
            .into_iter()
            .flat_map(|kid| {
                if kid.name != "AlternateContent" {
                    return vec![kid];
                }
                let mut choice = None;
                for part in kid.kids {
                    if part.name == "Fallback" && !part.kids.is_empty() {
                        return part.kids;
                    }
                    if part.name == "Choice" {
                        choice.get_or_insert(part.kids);
                    }
                }
                choice.unwrap_or_default()
            })
            .collect();
    }
    node.kids.shrink_to_fit();
    node
}
