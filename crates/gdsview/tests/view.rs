use gdsview::geom::Rect;
use gdsview::view::{view, Frame, Request, FLAT};
use gdsview::write::{Turn, Writer};
use gdsview::{read_bytes, Library, Limits};

fn lib(build: impl FnOnce(&mut Writer)) -> Library {
    let mut w = Writer::new(1e-9);
    build(&mut w);
    read_bytes(&w.finish(), &Limits::default()).unwrap()
}

fn block(cols: u16, rows: u16) -> Library {
    lib(|w| {
        w.cell("A");
        w.rect(1, 0, 0, 0, 80, 80);
        w.rect(2, 0, 10, 10, 20, 20);
        w.text(1, 0, [40, 40], "A1");
        w.end_cell();
        w.cell("TOP");
        // The AREF's far corners must fit in 32 bits.
        w.aref(
            "A",
            cols,
            rows,
            [[0, 0], [i32::from(cols) * 100, 0], [0, i32::from(rows) * 100]],
            Turn::default(),
        );
        w.end_cell();
    })
}

fn ask(library: &Library, window: Rect, scale: f64, depth: u32) -> Frame {
    let cell = library.cells.iter().position(|c| c.name == "TOP").unwrap() as u32;
    view(
        library,
        &Request {
            cell,
            window,
            scale,
            layers: vec![true; library.layers.len()],
            depth,
        },
    )
}

fn instances(frame: &Frame) -> usize {
    frame
        .groups
        .iter()
        .filter(|g| g.cell != FLAT)
        .map(|g| g.instances.len())
        .sum()
}

#[test]
fn only_what_the_window_shows_and_cells_stay_instances() {
    let library = block(1000, 1000);
    let frame = ask(&library, Rect::new(1000.0, 2000.0, 1499.0, 2299.0), 2.0, 32);
    assert_eq!(instances(&frame), 5 * 3);
    assert_eq!(frame.groups.len(), 1);
    // The cell's shapes are sent once, however often it is placed.
    assert_eq!(
        frame.groups[0].layers.iter().map(|l| l.rects.len() / 4).sum::<usize>(),
        2
    );
    assert!(!frame.truncated);
    assert_eq!(frame.labels.len(), 15);
}

#[test]
fn a_hidden_layer_is_not_sent() {
    let library = block(2, 2);
    let cell = library.cells.iter().position(|c| c.name == "TOP").unwrap() as u32;
    let window = Rect::new(0.0, 0.0, 200.0, 200.0);
    let frame = view(
        &library,
        &Request {
            cell,
            window,
            scale: 4.0,
            layers: vec![false, true],
            depth: 8,
        },
    );
    assert!(frame.groups.iter().flat_map(|g| &g.layers).all(|l| l.layer == 1));
}

#[test]
fn detail_below_a_pixel_is_dropped() {
    let library = block(4, 4);
    // 80 dbu are 16 px, the inner square 2 px; at a tenth of that the square is gone.
    let near = ask(&library, Rect::new(0.0, 0.0, 400.0, 400.0), 0.2, 8);
    assert_eq!(near.groups[0].layers.len(), 2);
    let frame = ask(&library, Rect::new(0.0, 0.0, 400.0, 400.0), 0.09, 8);
    // Cells this small are boxes, one for each layer.
    assert!(frame.groups.iter().all(|g| g.boxed));
}

#[test]
fn a_row_of_tiny_cells_is_one_box() {
    // Four rows of 4 abutting cells, at a scale where a cell is 4 px wide.
    let library = lib(|w| {
        w.cell("A");
        w.rect(1, 0, 0, 0, 100, 80);
        w.rect(2, 0, 10, 10, 20, 20);
        w.end_cell();
        w.cell("TOP");
        w.aref("A", 4, 4, [[0, 0], [400, 0], [0, 800]], Turn::default());
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 400.0, 800.0), 0.04, 8);
    assert_eq!(frame.groups.len(), 1);
    let group = &frame.groups[0];
    assert!(group.boxed && group.cell == FLAT);
    assert_eq!(group.layers.len(), 2);
    for layer in &group.layers {
        assert_eq!(layer.rects.len(), 4 * 4);
        assert_eq!(f64::from(layer.rects[2] - layer.rects[0]), 400.0);
    }
}

#[test]
fn too_many_shapes_thin_out_every_layer_alike() {
    let library = lib(|w| {
        w.cell("TOP");
        for layer in 1..=3 {
            for i in 0..100_000i32 {
                let (x, y) = (i % 1000 * 20, i / 1000 * 20);
                w.rect(layer, 0, x, y, x + 3 + i % 40, y + 2);
            }
        }
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 20_100.0, 2000.0), 1.0, 8);
    let counts: Vec<usize> = frame.groups[0].layers.iter().map(|l| l.rects.len() / 4).collect();
    assert_eq!(counts.len(), 3);
    assert!(counts.iter().all(|&n| n > 10_000), "{counts:?}");
    assert!(counts.iter().sum::<usize>() <= 160_000);
    // The long ones are what stays.
    assert!(frame.min_px > 4.0);
}

#[test]
fn a_huge_array_far_away_stays_small() {
    let library = block(30000, 30000);
    let all = Rect::new(0.0, 0.0, 3_000_000.0, 3_000_000.0);
    let started = std::time::Instant::now();
    let frame = ask(&library, all, 800.0 / 3_000_000.0, 8);
    assert!(instances(&frame) <= 700_000, "{}", instances(&frame));
    assert!(!frame.groups.is_empty());
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn depth_zero_gives_outlines_and_names() {
    let library = block(3, 1);
    let frame = ask(&library, Rect::new(0.0, 0.0, 300.0, 100.0), 4.0, 0);
    assert!(frame.groups.iter().all(|g| g.layers.is_empty()));
    assert_eq!(frame.outlines.len(), 3);
    assert_eq!(library.cells[frame.outlines[0].cell as usize].name, "A");
}

#[test]
fn a_big_cell_is_windowed_not_sent_whole() {
    let library = lib(|w| {
        w.cell("TOP");
        for i in 0..5000 {
            w.rect(1, 0, i * 100, 0, i * 100 + 50, 50);
        }
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 999.0, 100.0), 1.0, 8);
    assert_eq!(frame.groups.len(), 1);
    assert_eq!(frame.groups[0].cell, FLAT);
    assert_eq!(frame.groups[0].layers[0].rects.len() / 4, 10);
    // Coordinates are from the frame's origin, so they stay exact as f32.
    let first = &frame.groups[0].layers[0].rects[..4];
    assert_eq!(f64::from(first[0]) + frame.origin.0, 0.0);
    assert_eq!(f64::from(first[2]) + frame.origin.0, 50.0);
}

#[test]
fn a_tree_that_expands_without_end_stops() {
    // Ten levels of a hundred placements on top of each other: 10^20 shapes.
    let library = lib(|w| {
        w.cell("L0");
        w.rect(1, 0, 0, 0, 100, 100);
        w.end_cell();
        for level in 1..=10 {
            w.cell(
                if level == 10 {
                    "TOP".to_string()
                } else {
                    format!("L{level}")
                }
                .as_str(),
            );
            for _ in 0..100 {
                w.sref(&format!("L{}", level - 1), [0, 0], Turn::default());
            }
            w.end_cell();
        }
    });
    let started = std::time::Instant::now();
    let frame = ask(&library, Rect::new(0.0, 0.0, 100.0, 100.0), 5.0, 32);
    assert!(frame.truncated);
    assert!(started.elapsed().as_secs() < 10);
}

/// The numbers a frame holds, and the most it may.
fn floats(frame: &Frame) -> usize {
    let layer = |l: &gdsview::view::LayerData| l.rects.len() + l.counts.len() + l.points.len();
    let group = |g: &gdsview::view::Group| g.instances.len() * 6 + g.layers.iter().map(layer).sum::<usize>();
    frame.groups.iter().map(group).sum()
}
const MOST: usize = 16 << 20;

/// A polygon of `corners`, `size` across: a comb.
fn comb(corners: i32, size: i32) -> Vec<[i32; 2]> {
    let teeth = corners - 2;
    let mut out: Vec<[i32; 2]> = (0..teeth).map(|i| [(i64::from(i) * i64::from(size) / i64::from(teeth)) as i32, size / 2 + (i % 2) * size / 2]).collect();
    out.extend([[size, 0], [0, 0]]);
    out
}

#[test]
fn the_corners_of_a_large_cell_count() {
    let library = lib(|w| {
        w.cell("A");
        w.boundary(2, 0, &comb(50_000, 100_000));
        for i in 0..3001 {
            w.rect(1, 0, i, 0, i + 1, 1);
        }
        w.end_cell();
        w.cell("TOP");
        w.aref("A", 20, 20, [[0, 0], [2_000_000, 0], [0, 2_000_000]], Turn::default());
        w.end_cell();
    });
    // Each placement is 75 pixels wide, then 30: what fits is shown, however small.
    for wide in [1500.0, 600.0] {
        let frame = ask(&library, Rect::new(0.0, 0.0, 2e6, 2e6), wide / 2e6, 32);
        let sent = floats(&frame);
        assert!(sent > MOST / 2 && sent <= MOST, "{sent}");
        assert!(frame.truncated);
    }
}

#[test]
fn a_view_over_two_budgets_at_once_ends() {
    // The corners do not fit, and neither do the outlines of the cells left closed.
    let library = lib(|w| {
        w.cell("B");
        w.rect(1, 0, 0, 0, 1000, 1000);
        w.end_cell();
        w.cell("A");
        w.boundary(2, 0, &comb(50_000, 100_000));
        for i in 0..3001 {
            w.rect(1, 0, i, 0, i + 1, 1);
        }
        w.aref("B", 5, 5, [[0, 0], [100_000, 0], [0, 100_000]], Turn::default());
        w.end_cell();
        w.cell("TOP");
        w.aref("A", 20, 20, [[0, 0], [2_000_000, 0], [0, 2_000_000]], Turn::default());
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 2e6, 2e6), 1500.0 / 2e6, 1);
    assert!(frame.truncated && frame.outlines.len() == 5000);
    assert!(floats(&frame) <= MOST);
}

#[test]
fn boxes_count_over_all_layers() {
    let library = lib(|w| {
        w.cell("A");
        for layer in 0..300 {
            w.rect(layer, 0, 0, 0, 1000, 1000);
        }
        w.end_cell();
        w.cell("TOP");
        w.aref("A", 300, 100, [[0, 0], [600_000, 0], [0, 200_000]], Turn::default());
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 6e5, 2e5), 1500.0 / 6e5, 32);
    let sent = floats(&frame);
    assert!(sent > MOST / 2 && sent <= MOST, "{sent}");
    assert!(frame.truncated);
}

#[test]
fn the_shapes_of_placed_cells_count_together() {
    let library = lib(|w| {
        for i in 0..100 {
            w.cell(&format!("C{i}"));
            w.boundary(1, 0, &comb(100_000, 100_000));
            w.end_cell();
        }
        w.cell("TOP");
        for i in 0..100 {
            w.sref(&format!("C{i}"), [i % 10 * 100_000, i / 10 * 100_000], Turn::default());
        }
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 1e6, 1e6), 1500.0 / 1e6, 32);
    let sent = floats(&frame);
    assert!(sent > MOST / 2 && sent <= MOST, "{sent}");
    assert!(frame.truncated);
}

#[test]
fn a_large_cell_of_many_thin_layers_is_work() {
    // Nothing of it is large enough to see, and every placement looks at all of it.
    let library = lib(|w| {
        w.cell("A");
        for layer in 0..1000 {
            for i in 0..4 {
                w.rect(layer, 0, i * 333, 0, i * 333 + 1, 1);
            }
        }
        w.end_cell();
        w.cell("TOP");
        w.aref("A", 200, 200, [[0, 0], [200, 0], [0, 200]], Turn::default());
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 1200.0, 400.0), 0.05, 32);
    assert!(frame.truncated, "the work was not counted");
}

#[test]
fn references_that_draw_nothing_are_work() {
    let library = lib(|w| {
        w.cell("A");
        w.rect(1, 0, 0, 0, 1000, 1000);
        for _ in 0..5000 {
            w.sref("NOWHERE", [0, 0], Turn::default());
        }
        w.end_cell();
        w.cell("TOP");
        w.aref("A", 200, 200, [[0, 0], [200, 0], [0, 200]], Turn::default());
        w.end_cell();
    });
    let frame = ask(&library, Rect::new(0.0, 0.0, 1200.0, 1200.0), 1.0, 32);
    assert!(frame.truncated, "the work was not counted");
}
