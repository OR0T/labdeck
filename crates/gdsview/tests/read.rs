use std::io::Write as _;

use gdsview::geom::Rect;
use gdsview::write::{Turn, Writer};
use gdsview::{read_bytes, Error, Library, Limits};

fn lib(build: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::new(1e-9);
    build(&mut w);
    w.finish()
}

fn open(bytes: &[u8]) -> Library {
    read_bytes(bytes, &Limits::default()).expect("readable")
}

fn cell<'a>(library: &'a Library, name: &str) -> &'a gdsview::Cell {
    library.cells.iter().find(|c| c.name == name).expect("cell")
}

#[test]
fn units_layers_shapes_and_texts() {
    let library = open(&lib(|w| {
        w.cell("A");
        w.rect(10, 0, 0, 0, 100, 50);
        w.boundary(10, 1, &[[0, 0], [30, 0], [0, 30]]);
        w.boxed(3, 7, -10, -20, 0, 0);
        w.text(10, 0, [5, 6], "VDD");
        w.end_cell();
    }));
    assert!((library.metres_per_dbu - 1e-9).abs() < 1e-20);
    assert_eq!(library.layers, vec![(3, 7), (10, 0), (10, 1)]);
    let a = cell(&library, "A");
    assert_eq!(a.bbox, Some(Rect::new(-10.0, -20.0, 100.0, 50.0)));
    assert_eq!(a.own_shapes(), 3);
    assert_eq!(a.layers.iter().map(|l| l.rects.len()).sum::<usize>(), 2);
    assert_eq!(&*a.texts[0].text, "VDD");
    assert_eq!(a.texts[0].layer, 1);
    assert!(a.top);
}

#[test]
fn paths_of_every_type() {
    let boxes: Vec<Rect> = [(0, (0, 0)), (2, (0, 0)), (4, (30, 5)), (1, (0, 0))]
        .iter()
        .map(|&(kind, ext)| {
            let library = open(&lib(|w| {
                w.cell("P");
                w.path(1, 0, kind, 20, ext, &[[0, 0], [100, 0], [100, 100]]);
                w.end_cell();
            }));
            library.cells[0].bbox.unwrap()
        })
        .collect();
    assert_eq!(boxes[0], Rect::new(0.0, -10.0, 110.0, 100.0));
    assert_eq!(boxes[1], Rect::new(-10.0, -10.0, 110.0, 110.0));
    assert_eq!(boxes[2], Rect::new(-30.0, -10.0, 110.0, 105.0));
    assert_eq!(boxes[3], Rect::new(-10.0, -10.0, 110.0, 110.0));
}

#[test]
fn references_mirror_turn_magnify_and_array() {
    let library = open(&lib(|w| {
        // Referenced before it is defined.
        w.cell("TOP");
        w.sref(
            "A",
            [1000, 0],
            Turn {
                mirror: true,
                mag: 2.0,
                angle: 90.0,
            },
        );
        w.aref("A", 3, 2, [[0, 1000], [300, 1000], [0, 1200]], Turn::default());
        w.end_cell();
        w.cell("A");
        w.rect(1, 0, 0, 0, 10, 20);
        w.end_cell();
    }));
    let top = cell(&library, "TOP");
    assert!(top.top);
    assert!(!cell(&library, "A").top);
    assert_eq!(top.height, 1);
    assert_eq!(top.expanded, 7);
    // Mirrored: (10,20) -> (10,-20); doubled: (20,-40); turned: (40,20); moved: (1040,20).
    assert_eq!(
        top.refs[0].at.rect(&Rect::new(0.0, 0.0, 10.0, 20.0)),
        Rect::new(1000.0, 0.0, 1040.0, 20.0)
    );
    assert_eq!(top.refs[1].col, (100.0, 0.0));
    assert_eq!(top.refs[1].row, (0.0, 100.0));
    assert_eq!(top.bbox, Some(Rect::new(0.0, 0.0, 1040.0, 1120.0)));
}

#[test]
fn a_missing_cell_is_marked() {
    let library = open(&lib(|w| {
        w.cell("TOP");
        w.sref("GONE", [0, 0], Turn::default());
        w.end_cell();
    }));
    assert!(cell(&library, "GONE").missing);
}

#[test]
fn cycles_are_refused() {
    let bytes = lib(|w| {
        for (name, other) in [("A", "B"), ("B", "C"), ("C", "A")] {
            w.cell(name);
            w.sref(other, [0, 0], Turn::default());
            w.end_cell();
        }
    });
    assert!(matches!(read_bytes(&bytes, &Limits::default()), Err(Error::Cycle)));
}

#[test]
fn limits_hold() {
    let chain = lib(|w| {
        for i in 0..2000 {
            w.cell(&format!("C{i}"));
            w.sref(&format!("C{}", i + 1), [0, 0], Turn::default());
            w.end_cell();
        }
    });
    assert!(matches!(
        read_bytes(&chain, &Limits::default()),
        Err(Error::TooBig("depth"))
    ));
    let two = lib(|w| {
        w.cell("A");
        w.rect(1, 0, 0, 0, 1, 1);
        w.rect(2, 0, 0, 0, 1, 1);
        w.end_cell();
    });
    let small = |limits: Limits| matches!(read_bytes(&two, &limits), Err(Error::TooBig(_)));
    assert!(small(Limits {
        bytes: 40,
        ..Limits::default()
    }));
    assert!(small(Limits {
        records: 5,
        ..Limits::default()
    }));
    assert!(small(Limits {
        points: 3,
        ..Limits::default()
    }));
    assert!(small(Limits {
        elements: 1,
        ..Limits::default()
    }));
    assert!(small(Limits {
        layers: 1,
        ..Limits::default()
    }));
    assert!(small(Limits {
        cells: 0,
        ..Limits::default()
    }));
}

#[test]
fn gzip_is_told_by_its_magic_and_bounded() {
    let plain = lib(|w| {
        w.cell("A");
        w.rect(1, 0, 0, 0, 1, 1);
        w.end_cell();
    });
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&plain).unwrap();
    let gz = gz.finish().unwrap();
    assert_eq!(open(&gz).cells.len(), 1);
    assert!(matches!(
        read_bytes(
            &gz,
            &Limits {
                bytes: 60,
                ..Limits::default()
            }
        ),
        Err(Error::TooBig("bytes"))
    ));
    assert!(matches!(
        read_bytes(&gz[..gz.len() / 2], &Limits::default()),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn padding_after_the_end_is_fine_and_other_files_are_not_gdsii() {
    let mut bytes = lib(|w| {
        w.cell("A");
        w.end_cell();
    });
    bytes.extend([0u8; 2048]);
    assert_eq!(open(&bytes).cells.len(), 1);
    for junk in [
        &b""[..],
        b"%SEMI-OASIS\r\n",
        b"hello world, this is text",
        &[0, 4, 0, 2],
    ] {
        assert!(
            matches!(read_bytes(junk, &Limits::default()), Err(Error::Malformed(_))),
            "{junk:?}"
        );
    }
}

#[test]
fn a_layer_for_every_shape_counts_as_the_memory_it_takes() {
    let spread = |layers: u16| {
        lib(|w| {
            for cell in 0..200 {
                w.cell(&format!("C{cell}"));
                for i in 0..50 {
                    w.rect(i % layers, 0, 0, 0, 10, 10);
                }
                w.end_cell();
            }
        })
    };
    let limits = Limits {
        memory: 1 << 20,
        ..Limits::default()
    };
    assert!(read_bytes(&spread(1), &limits).is_ok());
    assert!(matches!(
        read_bytes(&spread(50), &limits),
        Err(Error::TooBig("memory"))
    ));
}
