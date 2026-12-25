//! No input makes the reader or the view panic.

use gdsview::geom::Rect;
use gdsview::view::{view, Request};
use gdsview::write::{Turn, Writer};
use gdsview::{read_bytes, Limits};
use proptest::prelude::*;

fn limits() -> Limits {
    Limits {
        bytes: 1 << 20,
        records: 10_000,
        points: 50_000,
        elements: 5_000,
        cells: 200,
        depth: 16,
        layers: 32,
        memory: 8 << 20,
    }
}

fn try_all(bytes: &[u8]) {
    let Ok(library) = read_bytes(bytes, &limits()) else {
        return;
    };
    for cell in 0..library.cells.len().min(8) as u32 {
        let all = library.cells[cell as usize]
            .bbox
            .unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0));
        for scale in [1e-9, 800.0 / all.size().max(1.0), 1e6] {
            view(
                &library,
                &Request {
                    cell,
                    window: all,
                    scale,
                    layers: vec![true; library.layers.len()],
                    depth: 16,
                },
            );
        }
    }
}

fn valid() -> Vec<u8> {
    let mut w = Writer::new(1e-9);
    w.cell("A");
    w.rect(1, 0, 0, 0, 10, 10);
    w.path(2, 0, 1, 5, (0, 0), &[[0, 0], [40, 0], [40, 40], [0, 0]]);
    w.text(1, 0, [1, 1], "a");
    w.end_cell();
    w.cell("TOP");
    w.sref(
        "A",
        [5, 5],
        Turn {
            mirror: true,
            mag: 3.0,
            angle: 33.0,
        },
    );
    w.aref("A", 100, 100, [[0, 0], [2000, 0], [0, 2000]], Turn::default());
    w.boundary(3, 0, &[[0, 0], [9, 0], [3, 7]]);
    w.end_cell();
    w.finish()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..2000)) {
        try_all(&bytes);
    }

    /// Records with a sensible frame and random contents reach further than random bytes.
    #[test]
    fn any_records(records in proptest::collection::vec(
        (any::<u8>(), proptest::collection::vec(any::<u8>(), 0..40)), 0..80)) {
        let mut w = Writer::new(1e-9);
        for (kind, mut data) in records {
            data.truncate(data.len() & !1);
            // Keep to the record types that mean something, mostly.
            let kind = kind % 0x32;
            w.record(kind, 0, &data);
        }
        try_all(&w.finish());
    }

    #[test]
    fn a_damaged_file(changes in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..12), cut in any::<prop::sample::Index>()) {
        let mut bytes = valid();
        for (at, value) in changes {
            let at = at.index(bytes.len());
            bytes[at] = value;
        }
        try_all(&bytes);
        bytes.truncate(cut.index(bytes.len()));
        try_all(&bytes);
    }
}
