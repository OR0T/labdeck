//! DrawingML colours: the theme's scheme, the slide's mapping onto it, and the modifiers.

use std::collections::HashMap;

use super::xml::Node;

pub type Rgb = [f64; 3];

#[derive(Default, Clone)]
pub struct Theme {
    pub colors: HashMap<String, Rgb>,
    /// Latin and East Asian faces.
    pub major: [String; 2],
    pub minor: [String; 2],
}

impl Theme {
    /// From a theme part's root.
    pub fn read(root: &Node) -> Theme {
        let mut theme = Theme::default();
        let Some(elements) = root.child("themeElements") else { return theme };
        if let Some(scheme) = elements.child("clrScheme") {
            // A scheme has twelve, and is read again for each master.
            for slot in scheme.elements().take(64).filter(|s| s.name.len() < 16) {
                if let Some(rgb) = slot.elements().next().and_then(|c| base(c, &theme, &HashMap::new())) {
                    theme.colors.insert(slot.name.clone(), rgb);
                }
            }
        }
        if let Some(fonts) = elements.child("fontScheme") {
            let pair = |name: &str| {
                let of = |tag: &str| fonts.path(&[name, tag]).and_then(|n| n.attr("typeface")).unwrap_or("").to_string();
                let hangul = fonts
                    .child(name)
                    .and_then(|n| n.children("font").find(|f| f.attr("script") == Some("Hang")))
                    .and_then(|f| f.attr("typeface"));
                let ea = of("ea");
                [of("latin"), if ea.is_empty() { hangul.unwrap_or("").to_string() } else { ea }]
            };
            theme.major = pair("majorFont");
            theme.minor = pair("minorFont");
        }
        theme
    }

    /// A typeface as written: a name, or "+mn-lt" and the like.
    pub fn font(&self, face: &str) -> String {
        let of = |pair: &[String; 2], rest: &str| {
            let [latin, east] = pair;
            if rest.starts_with("ea") { east.clone() } else { latin.clone() }
        };
        if let Some(rest) = face.strip_prefix("+mj-") {
            of(&self.major, rest)
        } else if let Some(rest) = face.strip_prefix("+mn-") {
            of(&self.minor, rest)
        } else {
            face.to_string()
        }
    }
}

pub fn hex(text: &str) -> Option<Rgb> {
    let text = text.get(text.len().checked_sub(6)?..)?;
    let value = u32::from_str_radix(text, 16).ok()?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8].map(f64::from))
}

pub fn css(rgb: Rgb, alpha: f64) -> String {
    let [r, g, b] = rgb.map(|c| c.round().clamp(0.0, 255.0) as u8);
    if alpha >= 0.999 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{:02x}", (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}

fn base(node: &Node, theme: &Theme, map: &HashMap<String, String>) -> Option<Rgb> {
    match node.name.as_str() {
        "srgbClr" => hex(node.attr("val")?),
        "sysClr" => hex(node.attr("lastClr").unwrap_or("000000")),
        "scrgbClr" => Some(["r", "g", "b"].map(|k| node.num(k).unwrap_or(0.0) / 100_000.0 * 255.0)),
        "prstClr" => Some(match node.attr("val")? {
            "white" => [255.0, 255.0, 255.0],
            "red" => [255.0, 0.0, 0.0],
            "green" => [0.0, 128.0, 0.0],
            "blue" => [0.0, 0.0, 255.0],
            "yellow" => [255.0, 255.0, 0.0],
            "gray" | "grey" => [128.0, 128.0, 128.0],
            _ => [0.0, 0.0, 0.0],
        }),
        "schemeClr" => {
            let name = node.attr("val")?;
            let name = map.get(name).map_or(name, String::as_str);
            let name = match name {
                "tx1" => "dk1",
                "bg1" => "lt1",
                "tx2" => "dk2",
                "bg2" => "lt2",
                other => other,
            };
            theme.colors.get(name).copied()
        }
        _ => None,
    }
}

pub fn lightness(rgb: Rgb, scale: f64, add: f64) -> Rgb {
    let [r, g, b] = rgb.map(|c| c / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    let (h, s) = if d < 1e-9 {
        (0.0, 0.0)
    } else {
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-9);
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h, s.min(1.0))
    };
    let l = (l * scale + add).clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r, g, b].map(|v| (v + m) * 255.0)
}

/// The colour an element holds: the element itself when it is a colour, else its first colour
/// child. `placeholder` is what "phClr" stands for.
pub fn read(node: &Node, theme: &Theme, map: &HashMap<String, String>, placeholder: Option<Rgb>) -> Option<(Rgb, f64)> {
    let is_color = |n: &Node| matches!(n.name.as_str(), "srgbClr" | "schemeClr" | "sysClr" | "prstClr" | "scrgbClr");
    let node = if is_color(node) { node } else { node.elements().find(|k| is_color(k))? };
    let mut rgb = if node.name == "schemeClr" && node.attr("val") == Some("phClr") { placeholder? } else { base(node, theme, map)? };
    let mut alpha = 1.0;
    for m in node.elements() {
        let v = m.num("val").unwrap_or(100_000.0) / 100_000.0;
        match m.name.as_str() {
            "lumMod" => rgb = lightness(rgb, v, 0.0),
            "lumOff" => rgb = lightness(rgb, 1.0, v),
            "tint" => rgb = rgb.map(|c| 255.0 - (255.0 - c) * v),
            "shade" => rgb = rgb.map(|c| c * v),
            "alpha" => alpha = v,
            _ => {}
        }
    }
    Some((rgb, alpha))
}
