//! What a window on a cell shows, sized to the screen rather than to the design: cells
//! placed many times stay one geometry and a list of placements, what is under a pixel
//! is dropped, and tiny cells become one box for each layer.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::time::{Duration, Instant};

use crate::geom::{Affine, Rect};
use crate::model::{Cell, Library, Ref};

/// The group that holds the shapes of large cells, already in the window's coordinates.
pub const FLAT: u32 = u32::MAX;

/// A cell with more shapes of its own than this is cut to the window shape by shape.
const BIG_CELL: usize = 3000;
/// A cell smaller than this on the screen is drawn as boxes.
const BOX_PX: f64 = 8.0;
const INSTANCES: usize = 300_000;
const SHAPES: usize = 160_000;
/// The most that is left out to make a picture fit: shapes under this many pixels.
const COARSEST: f64 = 64.0;
const WORK: u64 = 8_000_000;
/// What a view may take, whatever its counts say.
const TIME: Duration = Duration::from_secs(15);
/// The most numbers in one frame, 64 MiB of them. Shapes alone do not bound it: a polygon
/// may have a million corners.
const FLOATS: usize = 16 << 20;
/// What one layer of a group costs beside its shapes, in numbers.
const LAYER_FLOATS: usize = 24;
const OUTLINES: usize = 5_000;
const LABELS: usize = 1_500;

pub struct Request {
    pub cell: u32,
    /// In the cell's database units.
    pub window: Rect,
    /// Pixels to a database unit.
    pub scale: f64,
    /// Which layers to send, by layer index.
    pub layers: Vec<bool>,
    /// How many levels of cells to open; 0 gives outlines and names.
    pub depth: u32,
}

#[derive(Default)]
pub struct LayerData {
    pub layer: u32,
    /// `x0, y0, x1, y1` for each rectangle.
    pub rects: Vec<f32>,
    /// The number of corners of each polygon.
    pub counts: Vec<f32>,
    /// `x, y` of those corners.
    pub points: Vec<f32>,
}

pub struct Group {
    pub cell: u32,
    /// Stands for cells too small to draw: for each layer, a rectangle over a run of them.
    pub boxed: bool,
    /// `a, b, c, d, tx, ty` of each placement, from the frame's origin.
    pub instances: Vec<[f32; 6]>,
    pub layers: Vec<LayerData>,
}

/// A cell that was not opened.
pub struct Outline {
    pub cell: u32,
    pub rect: [f32; 4],
}

pub struct Label {
    pub layer: u32,
    pub at: [f32; 2],
    pub text: String,
}

pub struct Frame {
    /// What every coordinate of the frame is counted from.
    pub origin: (f64, f64),
    pub groups: Vec<Group>,
    pub outlines: Vec<Outline>,
    pub labels: Vec<Label>,
    /// Shapes smaller than this many pixels were left out.
    pub min_px: f64,
    /// Something was left out to keep the frame bounded.
    pub truncated: bool,
}

pub fn view(library: &Library, request: &Request) -> Frame {
    view_until(library, request, Instant::now() + TIME)
}

fn view_until(library: &Library, request: &Request, until: Instant) -> Frame {
    let mut min_px = 1.0;
    let mut share = false;
    loop {
        let mut walk = Walk::new(library, request, min_px, until);
        walk.share = share;
        walk.run();
        let cells = walk.cells();
        // It is large shapes that take many numbers, so leaving out small ones does not help:
        // the same again, with a share for every layer.
        if walk.filled && !share && walk.retrying() {
            share = true;
            continue;
        }
        // Too much for a screen: leave out more of the small things and try again.
        if walk.retrying() {
            min_px *= 2.0;
            continue;
        }
        return walk.frame(cells);
    }
}

/// A quick hash for pixel keys: the default one is most of the time of a wide view.
#[derive(Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u32(u32::from(b));
        }
    }
    fn write_u32(&mut self, v: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(v)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn write_i32(&mut self, v: i32) {
        self.write_u32(v as u32);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// A cell too small to draw, and the pixel rows its box covers.
struct Tiny {
    row: (i32, i32),
    rect: [f32; 4],
    cell: u32,
}

/// The placements of one group, and the largest magnification among them.
type Placed = (Vec<[f32; 6]>, f64);

struct Walk<'a> {
    library: &'a Library,
    request: &'a Request,
    scale: f64,
    min_px: f64,
    origin: (f64, f64),
    groups: HashMap<u32, Placed>,
    /// The order groups were first met, so that the answer is the same each time.
    order: Vec<u32>,
    tiny: Vec<Tiny>,
    flat: Vec<LayerData>,
    /// Where each layer is in `flat`, by layer index.
    slots: Vec<usize>,
    /// Pixels already holding a tiny box or a hairline.
    seen: HashSet<(u32, i32, i32, i32, i32), BuildHasherDefault<Mix>>,
    outlines: Vec<Outline>,
    labels: Vec<Label>,
    instances: usize,
    shapes: usize,
    /// Numbers in the frame so far.
    floats: usize,
    work: u64,
    until: Instant,
    /// A budget ran out.
    full: bool,
    /// The budget of numbers ran out.
    filled: bool,
    /// It did before: now each layer of a large cell gets its share of it.
    share: bool,
    /// The work budget or the time ran out: retrying would only spend it again.
    spent: bool,
}

impl<'a> Walk<'a> {
    fn new(library: &'a Library, request: &'a Request, min_px: f64, until: Instant) -> Self {
        let w = &request.window;
        let scale = if request.scale.is_finite() && request.scale > 0.0 {
            request.scale
        } else {
            1.0
        };
        let finite = |v: f64| if v.is_finite() { v.round() } else { 0.0 };
        Walk {
            library,
            request,
            scale,
            min_px,
            origin: (finite((w.x0 + w.x1) / 2.0), finite((w.y0 + w.y1) / 2.0)),
            groups: HashMap::new(),
            order: Vec::new(),
            tiny: Vec::new(),
            flat: Vec::new(),
            slots: vec![usize::MAX; library.layers.len()],
            seen: HashSet::default(),
            outlines: Vec::new(),
            labels: Vec::new(),
            instances: 0,
            shapes: 0,
            // The placements of the two groups that are already in place.
            floats: 12,
            work: 0,
            until,
            full: false,
            filled: false,
            share: false,
            spent: false,
        }
    }

    fn visible(&self, layer: u32) -> bool {
        self.request.layers.get(layer as usize).copied().unwrap_or(false)
    }

    fn spend(&mut self, amount: u64) -> bool {
        // The clock is read once in a while: at the first step, and then every few thousand.
        let look = self.work == 0 || self.work >> 12 != (self.work + amount) >> 12;
        self.work += amount;
        if self.work > WORK || (look && Instant::now() >= self.until) {
            self.full = true;
            self.spent = true;
        }
        !self.spent
    }

    /// Takes room for `more` numbers, if there is that much under `limit`.
    fn room(&mut self, more: usize, limit: usize) -> bool {
        let fits = self.floats + more <= limit;
        if fits {
            self.floats += more;
        } else {
            self.filled = true;
        }
        fits
    }

    fn run(&mut self) {
        let Some(cell) = self.library.cells.get(self.request.cell as usize) else {
            return;
        };
        if !cell.bbox.is_some_and(|b| b.meets(&self.request.window)) {
            return;
        }
        let mut stack = vec![(self.request.cell, Affine::ONE, 0u32)];
        while let Some((index, at, level)) = stack.pop() {
            let cell = &self.library.cells[index as usize];
            if self.retrying() || !self.spend(1) {
                break;
            }
            if cell.own_shapes() > BIG_CELL {
                self.flat_shapes(cell, &at);
            } else if !cell.layers.is_empty() {
                self.instance(index, &at);
            }
            self.texts(cell, &at);
            for r in &cell.refs {
                if self.spent {
                    break;
                }
                self.reference(r, &at, level, &mut stack);
            }
        }
    }

    /// A budget ran out and a pass that leaves out more will follow.
    fn retrying(&self) -> bool {
        !self.spent && (self.filled && !self.share || self.full && self.min_px < COARSEST)
    }

    fn instance(&mut self, cell: u32, at: &Affine) {
        if self.instances >= INSTANCES {
            self.full = true;
            return;
        }
        if !self.room(6, FLOATS) {
            return;
        }
        self.instances += 1;
        let entry = self.groups.entry(cell).or_insert_with(|| {
            self.order.push(cell);
            (Vec::new(), 0.0)
        });
        entry.1 = entry.1.max(at.scale());
        entry.0.push([
            at.a as f32,
            at.b as f32,
            at.c as f32,
            at.d as f32,
            (at.tx - self.origin.0) as f32,
            (at.ty - self.origin.1) as f32,
        ]);
    }

    /// The elements of a reference that the window shows.
    fn reference(&mut self, r: &Ref, parent: &Affine, level: u32, stack: &mut Vec<(u32, Affine, u32)>) {
        let child = &self.library.cells[r.cell as usize];
        // One that draws nothing is work too: a cell may hold millions of them.
        let Some(bbox) = child.bbox else {
            self.spend(1);
            return;
        };
        let base = parent.then(&r.at);
        let first = base.rect(&bbox);
        // The steps in the window's coordinates.
        let turn = |v: (f64, f64)| (parent.a * v.0 + parent.c * v.1, parent.b * v.0 + parent.d * v.1);
        let (col, row) = (turn(r.col), turn(r.row));
        let cols = if r.col == (0.0, 0.0) { 1 } else { r.cols };
        let rows = if r.row == (0.0, 0.0) { 1 } else { r.rows };
        let (columns, lines) = in_window(&first, &self.request.window, col, row, cols, rows);
        if columns.0 >= columns.1 || lines.0 >= lines.1 {
            self.spend(1);
            return;
        }
        let size = first.size() * self.scale;
        // Elements closer together than a pixel are not all worth a visit.
        let stride = |step: (f64, f64)| {
            let px = step.0.hypot(step.1) * self.scale;
            if size < 2.0 && px < 1.0 && px > 0.0 {
                (1.0 / px).min(1e6) as u32
            } else {
                1
            }
        };
        let (si, sj) = (stride(col).max(1), stride(row).max(1));
        let mut j = lines.0;
        while j < lines.1 {
            let mut i = columns.0;
            while i < columns.1 {
                if !self.spend(1) {
                    return;
                }
                let dx = f64::from(i) * col.0 + f64::from(j) * row.0;
                let dy = f64::from(i) * col.1 + f64::from(j) * row.1;
                i = i.saturating_add(si);
                let rect = Rect::new(first.x0 + dx, first.y0 + dy, first.x1 + dx, first.y1 + dy);
                if !rect.meets(&self.request.window) {
                    continue;
                }
                let mut at = base;
                at.tx += dx;
                at.ty += dy;
                if size < 2.0 && !self.new_pixel(r.cell, &rect) {
                    continue;
                }
                if level >= self.request.depth {
                    if self.outlines.len() < OUTLINES {
                        self.outlines.push(Outline {
                            cell: r.cell,
                            rect: self.local(&rect),
                        });
                    } else {
                        self.full = true;
                        // More outlines would not fit however small they were.
                        return;
                    }
                } else if size < BOX_PX * self.min_px.min(2.0) {
                    if self.tiny.len() >= INSTANCES {
                        self.full = true;
                        return;
                    }
                    let w = &self.request.window;
                    let px = |v: f64, from: f64| ((v - from) * self.scale).round() as i32;
                    self.tiny.push(Tiny {
                        row: (px(rect.y0, w.y0), px(rect.y1, w.y0)),
                        rect: self.local(&rect),
                        cell: r.cell,
                    });
                } else if stack.len() < INSTANCES {
                    stack.push((r.cell, at, level + 1));
                } else {
                    self.full = true;
                    return;
                }
            }
            j = j.saturating_add(sj);
        }
    }

    /// Whether no other tiny placement of the cell has taken this pixel.
    fn new_pixel(&mut self, cell: u32, r: &Rect) -> bool {
        let w = &self.request.window;
        let px = |v: f64, from: f64| ((v - from) * self.scale) as i32;
        self.seen.len() < 1_000_000 && self.seen.insert((cell, px(r.x0, w.x0), px(r.y0, w.y0), -1, -1))
    }

    fn local(&self, r: &Rect) -> [f32; 4] {
        [
            (r.x0 - self.origin.0) as f32,
            (r.y0 - self.origin.1) as f32,
            (r.x1 - self.origin.0) as f32,
            (r.y1 - self.origin.1) as f32,
        ]
    }

    /// The shapes of a large cell that are in the window and large enough to see.
    fn flat_shapes(&mut self, cell: &Cell, at: &Affine) {
        let square = (at.b == 0.0 && at.c == 0.0) || (at.a == 0.0 && at.d == 0.0);
        let as_rect = |r: &[i32; 4]| at.rect(&Rect::new(r[0].into(), r[1].into(), r[2].into(), r[3].into()));
        let px = self.scale;
        let window = self.request.window;
        let origin = self.origin;
        let mut left = cell.layers.iter().filter(|l| self.visible(l.layer)).count();
        for layer in &cell.layers {
            if !self.visible(layer.layer) || !self.spend((layer.len() / 8).max(1) as u64) {
                continue;
            }
            // On the last pass each layer gets its share of what is left, so none goes missing.
            let limit = if self.min_px < COARSEST {
                SHAPES
            } else {
                self.shapes + (SHAPES - self.shapes) / left
            };
            let most = if self.share {
                self.floats + (FLOATS - self.floats) / left
            } else {
                FLOATS
            };
            left -= 1;
            if self.slots[layer.layer as usize] == usize::MAX {
                self.slots[layer.layer as usize] = self.flat.len();
                self.flat.push(LayerData {
                    layer: layer.layer,
                    ..LayerData::default()
                });
            }
            let slot = self.slots[layer.layer as usize];
            let polygons = layer.boxes.iter().enumerate().map(|(i, b)| (b, Some(i)));
            for (bounds, polygon) in layer.rects.iter().map(|r| (r, None)).chain(polygons) {
                let rect = as_rect(bounds);
                if !rect.meets(&window) || rect.size() * px < self.min_px {
                    continue;
                }
                // Hairlines that fall on the same pixels draw the same picture.
                if (rect.x1 - rect.x0).min(rect.y1 - rect.y0) * px < 1.0 {
                    let p = |v: f64, from: f64| ((v - from) * px) as i32;
                    let key = (
                        layer.layer | 0x8000_0000,
                        p(rect.x0, window.x0),
                        p(rect.y0, window.y0),
                        p(rect.x1, window.x0),
                        p(rect.y1, window.y0),
                    );
                    if self.seen.len() < 1_000_000 && !self.seen.insert(key) {
                        continue;
                    }
                }
                if self.shapes >= limit {
                    self.full = true;
                    if self.min_px < COARSEST {
                        return;
                    }
                    break;
                }
                let numbers = match polygon {
                    Some(i) => layer.polygon(i).len() * 2 + 1,
                    None if square => 4,
                    None => 9,
                };
                if !self.room(numbers, most) {
                    if self.retrying() {
                        return;
                    }
                    // A smaller one may still fit.
                    continue;
                }
                self.shapes += 1;
                let out = &mut self.flat[slot];
                let mut corner = |x: f64, y: f64| {
                    out.points.push((x - origin.0) as f32);
                    out.points.push((y - origin.1) as f32);
                };
                match polygon {
                    Some(i) => {
                        let points = layer.polygon(i);
                        for p in points {
                            let (x, y) = at.point(p[0].into(), p[1].into());
                            corner(x, y);
                        }
                        out.counts.push(points.len() as f32);
                    }
                    None if square => {
                        let r = [
                            rect.x0 - origin.0,
                            rect.y0 - origin.1,
                            rect.x1 - origin.0,
                            rect.y1 - origin.1,
                        ];
                        out.rects.extend(r.map(|v| v as f32));
                    }
                    None => {
                        let [x0, y0, x1, y1] = bounds.map(f64::from);
                        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                            let (x, y) = at.point(x, y);
                            corner(x, y);
                        }
                        out.counts.push(4.0);
                    }
                }
            }
        }
    }

    fn texts(&mut self, cell: &Cell, at: &Affine) {
        // Text of a cell that is small on the screen could not be read.
        let large = cell.bbox.is_some_and(|b| at.rect(&b).size() * self.scale >= 30.0);
        if !large || cell.texts.is_empty() || !self.spend((cell.texts.len() / 8) as u64) {
            return;
        }
        let w = self.request.window;
        for t in &cell.texts {
            if self.labels.len() >= LABELS {
                return;
            }
            let (x, y) = at.point(t.at[0].into(), t.at[1].into());
            if self.visible(t.layer) && x >= w.x0 && x <= w.x1 && y >= w.y0 && y <= w.y1 {
                self.labels.push(Label {
                    layer: t.layer,
                    at: [(x - self.origin.0) as f32, (y - self.origin.1) as f32],
                    text: t.text.to_string(),
                });
            }
        }
    }

    /// Runs of tiny cells that touch along a row, as one box on each layer any of them draws on.
    fn boxes(&mut self) -> Vec<LayerData> {
        self.tiny
            .sort_unstable_by(|a, b| a.row.cmp(&b.row).then(a.rect[0].total_cmp(&b.rect[0])));
        let gap = (1.0 / self.scale) as f32;
        let mut out: Vec<LayerData> = Vec::new();
        let mut slots: Vec<usize> = vec![usize::MAX; self.library.layers.len()];
        let mut used = vec![false; self.library.layers.len()];
        let mut on: Vec<u32> = Vec::new();
        let tiny = std::mem::take(&mut self.tiny);
        let mut i = 0;
        while i < tiny.len() && self.floats + 4 <= FLOATS {
            let row = tiny[i].row;
            let mut run = tiny[i].rect;
            let mut last = u32::MAX;
            while let Some(t) = tiny.get(i).filter(|t| t.row == row && t.rect[0] <= run[2] + gap) {
                run = [
                    run[0],
                    run[1].min(t.rect[1]),
                    run[2].max(t.rect[2]),
                    run[3].max(t.rect[3]),
                ];
                if t.cell != last {
                    last = t.cell;
                    for (layer, _) in &self.library.cells[t.cell as usize].layer_boxes {
                        if !used[*layer as usize] {
                            used[*layer as usize] = true;
                            on.push(*layer);
                        }
                    }
                }
                i += 1;
            }
            for layer in on.drain(..) {
                let at = layer as usize;
                used[at] = false;
                if !self.visible(layer) {
                    continue;
                }
                if slots[at] == usize::MAX {
                    slots[at] = out.len();
                    out.push(LayerData {
                        layer,
                        ..LayerData::default()
                    });
                }
                let rects = &mut out[slots[at]].rects;
                if rects.len() >= SHAPES * 4 {
                    self.full = true;
                } else if self.room(4, FLOATS) {
                    rects.extend(run);
                }
            }
        }
        self.filled |= i < tiny.len();
        out.sort_by_key(|l| l.layer);
        out
    }

    /// The geometry each placed cell needs, once.
    fn cells(&mut self) -> Vec<Group> {
        let mut groups = Vec::with_capacity(self.order.len() + 2);
        for index in std::mem::take(&mut self.order) {
            if self.retrying() {
                break;
            }
            let Some((instances, magnified)) = self.groups.remove(&index) else {
                continue;
            };
            let cell = &self.library.cells[index as usize];
            let mut layers = Vec::new();
            // The smallest length, in the cell's units, that any placement shows.
            let least = self.min_px / (self.scale * magnified);
            let big =
                |r: &[i32; 4]| (f64::from(r[2]) - f64::from(r[0])).max(f64::from(r[3]) - f64::from(r[1])) >= least;
            for l in &cell.layers {
                if !self.visible(l.layer) {
                    continue;
                }
                let mut out = LayerData {
                    layer: l.layer,
                    ..LayerData::default()
                };
                for r in l.rects.iter().filter(|r| big(r)) {
                    if !self.room(4, FLOATS) {
                        break;
                    }
                    out.rects.extend(r.map(|v| v as f32));
                }
                for (i, _) in l.boxes.iter().enumerate().filter(|(_, b)| big(b)) {
                    let points = l.polygon(i);
                    if !self.room(points.len() * 2 + 1, FLOATS) {
                        continue;
                    }
                    out.counts.push(points.len() as f32);
                    out.points
                        .extend(points.iter().flat_map(|p| [p[0] as f32, p[1] as f32]));
                }
                if (!out.rects.is_empty() || !out.counts.is_empty()) && self.room(LAYER_FLOATS, FLOATS) {
                    layers.push(out);
                }
            }
            if !layers.is_empty() {
                groups.push(Group {
                    cell: index,
                    boxed: false,
                    instances,
                    layers,
                });
            }
        }
        groups
    }

    /// Everything the walk met, with the shapes of the placed `cells`.
    fn frame(mut self, mut groups: Vec<Group>) -> Frame {
        let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let boxes = self.boxes();
        if !boxes.is_empty() {
            groups.insert(
                0,
                Group {
                    cell: FLAT,
                    boxed: true,
                    instances: vec![identity],
                    layers: boxes,
                },
            );
        }
        self.flat.retain(|l| !l.rects.is_empty() || !l.counts.is_empty());
        if !self.flat.is_empty() {
            groups.push(Group {
                cell: FLAT,
                boxed: false,
                instances: vec![identity],
                layers: self.flat,
            });
        }
        Frame {
            origin: self.origin,
            groups,
            outlines: self.outlines,
            labels: self.labels,
            min_px: self.min_px,
            truncated: self.full || self.filled,
        }
    }
}

/// Which columns and rows of an array can show in the window, as half-open ranges.
fn in_window(
    first: &Rect,
    window: &Rect,
    col: (f64, f64),
    row: (f64, f64),
    cols: u32,
    rows: u32,
) -> ((u32, u32), (u32, u32)) {
    let all = ((0, cols), (0, rows));
    if cols <= 1 && rows <= 1 {
        return all;
    }
    // A single row or column leaves its step free: any step across will do to solve.
    let row = if rows <= 1 { (-col.1, col.0) } else { row };
    let col = if cols <= 1 { (row.1, -row.0) } else { col };
    let det = col.0 * row.1 - col.1 * row.0;
    if det.abs() <= 1e-9 * col.0.hypot(col.1) * row.0.hypot(row.1) || !det.is_finite() {
        return all;
    }
    // The offsets that bring the first element into the window, as column and row numbers.
    let mut found = Rect::EMPTY;
    for dx in [window.x0 - first.x1, window.x1 - first.x0] {
        for dy in [window.y0 - first.y1, window.y1 - first.y0] {
            found.add((dx * row.1 - dy * row.0) / det, (dy * col.0 - dx * col.1) / det);
        }
    }
    let range = |low: f64, high: f64, n: u32| {
        let from = low.floor().clamp(0.0, f64::from(n)) as u32;
        let to = (high.ceil() + 1.0).clamp(0.0, f64::from(n)) as u32;
        (from, to.max(from))
    };
    (range(found.x0, found.x1, cols), range(found.y0, found.y1, rows))
}

impl Library {
    /// The cell to open first: the top cell with the most under it.
    pub fn main_cell(&self) -> Option<u32> {
        (0..self.cells.len())
            .filter(|&i| self.cells[i].top && !self.cells[i].missing)
            .max_by_key(|&i| (self.cells[i].height, self.cells[i].expanded, std::cmp::Reverse(i)))
            .map(|i| i as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::{Turn, Writer};
    use crate::{read_bytes, Limits};

    #[test]
    fn a_view_ends_when_its_time_is_up() {
        let mut w = Writer::new(1e-9);
        w.cell("A");
        w.rect(1, 0, 0, 0, 100, 100);
        w.end_cell();
        w.cell("TOP");
        w.aref("A", 300, 300, [[0, 0], [30_000, 0], [0, 30_000]], Turn::default());
        w.end_cell();
        let library = read_bytes(&w.finish(), &Limits::default()).unwrap();
        let request = Request {
            cell: library.main_cell().unwrap(),
            window: Rect::new(0.0, 0.0, 30_000.0, 30_000.0),
            scale: 1.0,
            layers: vec![true],
            depth: 8,
        };
        let placed = |frame: &Frame| frame.groups.iter().map(|g| g.instances.len()).sum::<usize>();
        let whole = view(&library, &request);
        assert_eq!((placed(&whole), whole.truncated), (90_000, false));
        let late = view_until(&library, &request, Instant::now());
        assert!(late.truncated && placed(&late) < 10_000, "{}", placed(&late));
    }
}
