//! Makes the layouts the measurements use: a library of 200 cells like standard cells, and
//! a block of 100,000 of them with routing over them.
//!
//! `cargo run -p gdsview --example makegds -- <folder>`

use gdsview::write::{Turn, Writer};

const ROW: i32 = 270;
const PITCH: i32 = 54;

struct Random(u64);
impl Random {
    fn below(&mut self, n: u32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(n.max(1))) as i32
    }
}

fn width(cell: usize) -> i32 {
    PITCH * (2 + (cell as i32 * 7) % 11)
}

fn library(w: &mut Writer, random: &mut Random) {
    for i in 0..200 {
        let wide = width(i);
        w.cell(&format!("CELL{i:03}"));
        w.rect(1, 0, 0, ROW / 2, wide, ROW);
        for y in [30, 170] {
            w.rect(2, 0, 20, y, wide - 20, y + 70);
        }
        for k in 0..wide / PITCH {
            let x = k * PITCH + 17;
            w.rect(7, 0, x, 10, x + 20, ROW - 10);
            w.rect(
                16,
                0,
                x + 26,
                40 + random.below(4) * 10,
                x + 44,
                58 + random.below(4) * 10,
            );
            w.rect(16, 0, x + 26, 190, x + 44, 208);
        }
        for y in [-9, ROW - 9] {
            w.rect(19, 0, 0, y, wide, y + 18);
        }
        for pin in 0..3 {
            let x = 20 + random.below((wide - 40) as u32);
            w.path(
                19,
                0,
                2,
                18,
                (0, 0),
                &[
                    [x, 60],
                    [x, 140],
                    [(x + 40).min(wide - 10), 140],
                    [(x + 40).min(wide - 10), 210],
                ],
            );
            w.text(19, 251, [x, 100], ["A", "B", "Y"][pin]);
        }
        w.boundary(
            20,
            0,
            &[
                [10, 100],
                [wide - 10, 100],
                [wide - 10, 118],
                [28, 118],
                [28, 160],
                [10, 160],
            ],
        );
        w.end_cell();
    }
}

fn block(random: &mut Random) -> Vec<u8> {
    let mut w = Writer::new(1e-9);
    library(&mut w, random);
    w.cell("BLOCK");
    let die = 100_000;
    let (mut x, mut row) = (0, 0);
    for _ in 0..100_000 {
        let cell = random.below(200) as usize;
        if x + width(cell) > die {
            x = 0;
            row += 1;
        }
        // Every other row is flipped, sharing its rail.
        let flipped = row % 2 == 1;
        let at = [x, row * ROW + if flipped { ROW } else { 0 }];
        w.sref(
            &format!("CELL{cell:03}"),
            at,
            Turn {
                mirror: flipped,
                ..Turn::default()
            },
        );
        x += width(cell);
    }
    let high = (row + 1) * ROW;
    for i in 0..400_000u32 {
        let layer = 30 + (i % 4) as u16 * 10;
        let (x, y) = (random.below(die as u32), random.below(high as u32));
        let long = 100 + random.below(if i % 50 == 0 { 20_000 } else { 1_500 });
        let thick = 18 + (i % 4) as i32 * 6;
        if i % 4 == 0 {
            w.path(
                layer,
                0,
                2,
                thick,
                (0, 0),
                &[[x, y], [x + long, y], [x + long, y + long / 2]],
            );
        } else if i % 2 == 0 {
            w.rect(layer, 0, x, y, x + long, y + thick);
        } else {
            w.rect(layer, 0, x, y, x + thick, y + long);
        }
        if i % 3 == 0 {
            w.rect(layer + 1, 0, x - 9, y - 9, x + 9, y + 9);
        }
    }
    for i in 0..60 {
        w.rect(90, 0, i * die / 60, 0, i * die / 60 + 200, high);
    }
    w.text(90, 0, [die / 2, high / 2], "VDD");
    w.end_cell();
    w.finish()
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder to write into");
    let mut random = Random(0x1234_5678_9abc_def1);
    let mut w = Writer::new(1e-9);
    library(&mut w, &mut random);
    std::fs::write(format!("{folder}/stdcells.gds"), w.finish()).expect("write");
    std::fs::write(format!("{folder}/block.gds"), block(&mut random)).expect("write");
    let names = [
        (1, "nwell"),
        (2, "active"),
        (7, "gate"),
        (16, "contact"),
        (19, "M1"),
        (20, "M2"),
        (30, "M3"),
        (40, "M4"),
        (50, "M5"),
        (60, "M6"),
        (90, "power"),
    ];
    let mut lyp = String::from("<?xml version=\"1.0\"?>\n<layer-properties>\n");
    let colours = [
        "#808080", "#00a000", "#d03030", "#505050", "#3060e0", "#c000c0", "#e08000", "#00a0a0", "#a0a000", "#8060ff",
        "#e04080",
    ];
    for ((layer, name), colour) in names.iter().zip(colours) {
        lyp += &format!("<properties><frame-color>{colour}</frame-color><fill-color>{colour}</fill-color><name>{name}</name><source>{layer}/0@1</source></properties>\n");
    }
    std::fs::write(format!("{folder}/block.lyp"), lyp + "</layer-properties>\n").expect("write");
}
