use gdsview::lyp::{parse, styles};

const LYP: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<layer-properties>
 <properties>
  <frame-color>#ff0000</frame-color>
  <fill-color>#00ff00</fill-color>
  <dither-pattern>C1</dither-pattern>
  <visible>false</visible>
  <name>metal &amp; more</name>
  <source>20/0@1</source>
 </properties>
 <properties>
  <name>group</name>
  <source>*/*@*</source>
  <group-members>
   <frame-color>#0000ff</frame-color>
   <dither-pattern>I1</dither-pattern>
   <name>via</name>
   <source>via 10/5@1</source>
  </group-members>
 </properties>
 <custom-dither-pattern>
  <pattern><line>*.</line><line>.*</line></pattern>
  <order>2</order><name>zero</name>
 </custom-dither-pattern>
 <custom-dither-pattern>
  <pattern><line>**..</line><line>....</line></pattern>
  <order>1</order><name>one</name>
 </custom-dither-pattern>
</layer-properties>
"##;

#[test]
fn names_colours_patterns_and_order() {
    let entries = parse(LYP);
    assert_eq!(entries.len(), 2);
    let (metal, via) = (&entries[0], &entries[1]);
    assert_eq!(
        (metal.layer, metal.datatype, metal.name.as_str()),
        (20, 0, "metal & more")
    );
    assert_eq!(
        (metal.frame, metal.fill, metal.visible),
        (Some(0xff0000), Some(0x00ff00), false)
    );
    // C1 is the second custom pattern, tiled to 32 by 32.
    let pattern = metal.pattern.unwrap();
    assert_eq!((pattern[0], pattern[1], pattern[2]), (0x3333_3333, 0, 0x3333_3333));
    assert_eq!(
        (via.layer, via.datatype, via.frame, via.visible),
        (10, 5, Some(0x0000ff), true)
    );
    assert_eq!(via.pattern, Some([0; 32]));
}

#[test]
fn layers_follow_the_file_then_their_numbers() {
    let found = styles(&[(1, 0), (10, 5), (20, 0)], Some(LYP));
    let order: Vec<u16> = found.iter().map(|s| s.layer).collect();
    assert_eq!(order, [20, 10, 1]);
    assert_eq!(found[0].index, 2);
}

#[test]
fn a_layer_keeps_its_colour_whatever_else_a_file_has() {
    let colour = |layers: &[(u16, u16)]| styles(layers, None).iter().find(|s| s.layer == 7).unwrap().frame;
    assert_eq!(colour(&[(7, 0)]), colour(&[(1, 0), (2, 0), (7, 0), (99, 1)]));
}

#[test]
fn broken_files_give_nothing_and_do_not_panic() {
    for junk in [
        "",
        "<",
        "<properties>",
        "<properties><source>a/b</source></properties>",
        "&&&<<<>>>",
        "<source>1/2</source>",
    ] {
        assert!(parse(junk).is_empty(), "{junk}");
    }
    let mut deep = "<group-members>".repeat(100_000);
    deep.push_str("<source>1/2@1</source>");
    parse(&deep);
    parse("<custom-dither-pattern><pattern><line></line></pattern></custom-dither-pattern><properties><source>1/1</source><dither-pattern>C0</dither-pattern></properties>");
}
