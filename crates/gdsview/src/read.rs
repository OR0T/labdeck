//! The GDSII stream format: records of `length, type, data type, data`, big-endian.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{self, BufRead, BufReader, Read};
use std::mem::{size_of, size_of_val};

use crate::geom::{Affine, Rect};
use crate::model::{Cell, CellLayer, Library, Point, Ref, Text};

/// What a file may hold before it is refused.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Bytes of the stream, after gzip.
    pub bytes: u64,
    pub records: u64,
    /// Corners of all shapes.
    pub points: u64,
    /// Shapes, texts and references.
    pub elements: u64,
    pub cells: usize,
    /// Levels of cells inside cells.
    pub depth: u32,
    /// Different layer/datatype pairs.
    pub layers: usize,
    /// Bytes the library may take in memory, roughly. The counts above do not bound it: one
    /// shape on a layer of its own costs its cell twenty times what it costs beside others.
    pub memory: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            bytes: 768 << 20,
            records: 60_000_000,
            points: 60_000_000,
            elements: 15_000_000,
            cells: 100_000,
            depth: 100,
            layers: 1024,
            memory: 1536 << 20,
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The file is not GDSII, or is cut short or broken.
    Malformed(&'static str),
    TooBig(&'static str),
    /// Cells that contain each other.
    Cycle,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "cannot read: {e}"),
            Error::Malformed(what) => write!(f, "not a readable GDSII file: {what}"),
            Error::TooBig(what) => write!(f, "over the limit: {what}"),
            Error::Cycle => write!(f, "cells contain each other"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::UnexpectedEof => Error::Malformed("cut short"),
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => Error::Malformed("bad compressed data"),
            _ => Error::Io(e),
        }
    }
}

pub fn read_bytes(bytes: &[u8], limits: &Limits) -> Result<Library, Error> {
    read(bytes, limits)
}

/// Reads a GDSII stream, gzipped or not (told apart by the gzip magic, not by a name).
pub fn read(source: impl Read, limits: &Limits) -> Result<Library, Error> {
    let mut source = BufReader::with_capacity(1 << 16, source);
    if source.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        let gz = flate2::bufread::MultiGzDecoder::new(source);
        parse(BufReader::with_capacity(1 << 16, gz), limits)
    } else {
        parse(source, limits)
    }
}

const HEADER: u8 = 0x00;
const LIBNAME: u8 = 0x02;
const UNITS: u8 = 0x03;
const ENDLIB: u8 = 0x04;
const BGNSTR: u8 = 0x05;
const STRNAME: u8 = 0x06;
const ENDSTR: u8 = 0x07;
const BOUNDARY: u8 = 0x08;
const PATH: u8 = 0x09;
const SREF: u8 = 0x0a;
const AREF: u8 = 0x0b;
const TEXT: u8 = 0x0c;
const LAYER: u8 = 0x0d;
const DATATYPE: u8 = 0x0e;
const WIDTH: u8 = 0x0f;
const XY: u8 = 0x10;
const ENDEL: u8 = 0x11;
const SNAME: u8 = 0x12;
const COLROW: u8 = 0x13;
const NODE: u8 = 0x15;
const TEXTTYPE: u8 = 0x16;
const STRING: u8 = 0x19;
const STRANS: u8 = 0x1a;
const MAG: u8 = 0x1b;
const ANGLE: u8 = 0x1c;
const PATHTYPE: u8 = 0x21;
const BOX: u8 = 0x2d;
const BOXTYPE: u8 = 0x2e;
const BGNEXTN: u8 = 0x30;
const ENDEXTN: u8 = 0x31;

/// What a cell costs before anything is in it, and each layer it draws on.
const CELL_BYTES: usize = 512;
const LAYER_BYTES: usize = 480;

/// Coordinates an element's XY may hold before the element is refused.
const ELEMENT_POINTS: usize = 1 << 20;
const NAME_BYTES: usize = 512;
const TEXT_BYTES: usize = 512;

fn i16_at(data: &[u8], i: usize) -> Result<i16, Error> {
    match data.get(i * 2..i * 2 + 2) {
        Some(b) => Ok(i16::from_be_bytes([b[0], b[1]])),
        None => Err(Error::Malformed("a record is too short")),
    }
}

fn i32_of(data: &[u8]) -> Result<i32, Error> {
    match data.get(..4) {
        Some(b) => Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]])),
        None => Err(Error::Malformed("a record is too short")),
    }
}

/// GDSII's 8-byte real: sign, a power of 16 in excess 64, and a 56-bit fraction.
pub(crate) fn real8(data: &[u8], i: usize) -> Result<f64, Error> {
    let Some(b) = data.get(i * 8..i * 8 + 8) else {
        return Err(Error::Malformed("a record is too short"));
    };
    let mut fraction = 0u64;
    for &byte in &b[1..] {
        fraction = fraction << 8 | u64::from(byte);
    }
    let value = fraction as f64 / (1u64 << 56) as f64 * 16f64.powi(i32::from(b[0] & 0x7f) - 64);
    Ok(if b[0] & 0x80 != 0 { -value } else { value })
}

/// A string record, NUL padded; control characters are replaced.
fn string(data: &[u8], limit: usize) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len()).min(limit);
    String::from_utf8_lossy(&data[..end])
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The element being read.
#[derive(Default)]
struct Element {
    kind: u8,
    layer: u16,
    datatype: u16,
    width: i32,
    pathtype: i16,
    ext: (i32, i32),
    xy: Vec<Point>,
    name: String,
    text: String,
    mirror: bool,
    mag: f64,
    angle: f64,
    cols: i16,
    rows: i16,
}

#[derive(Default)]
struct Building {
    cell: Cell,
    layers: BTreeMap<(u16, u16), CellLayer>,
    /// `(layer, datatype)` of each text, until layers have numbers.
    text_layers: Vec<(u16, u16)>,
    defined: bool,
}

struct Parser<'a> {
    limits: &'a Limits,
    cells: Vec<Building>,
    by_name: HashMap<String, u32>,
    layers: std::collections::BTreeSet<(u16, u16)>,
    points: u64,
    elements: u64,
    memory: u64,
}

impl Parser<'_> {
    fn hold(&mut self, bytes: usize) -> Result<(), Error> {
        self.memory += bytes as u64;
        if self.memory > self.limits.memory {
            return Err(Error::TooBig("memory"));
        }
        Ok(())
    }

    fn cell(&mut self, name: &str) -> Result<u32, Error> {
        if let Some(&at) = self.by_name.get(name) {
            return Ok(at);
        }
        if self.cells.len() >= self.limits.cells {
            return Err(Error::TooBig("cells"));
        }
        self.hold(CELL_BYTES + 2 * name.len())?;
        let at = self.cells.len() as u32;
        let cell = Cell {
            name: name.to_string(),
            missing: true,
            top: true,
            ..Cell::default()
        };
        self.cells.push(Building {
            cell,
            ..Building::default()
        });
        self.by_name.insert(name.to_string(), at);
        Ok(at)
    }

    fn layer(&mut self, key: (u16, u16)) -> Result<(), Error> {
        if self.layers.insert(key) && self.layers.len() > self.limits.layers {
            return Err(Error::TooBig("layers"));
        }
        Ok(())
    }

    fn polygon(&mut self, into: usize, key: (u16, u16), mut points: Vec<Point>) -> Result<(), Error> {
        // GDSII repeats the first corner at the end.
        if points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() < 3 {
            return Ok(());
        }
        self.layer(key)?;
        let mut bounds = [points[0][0], points[0][1], points[0][0], points[0][1]];
        for p in &points {
            bounds = [
                bounds[0].min(p[0]),
                bounds[1].min(p[1]),
                bounds[2].max(p[0]),
                bounds[3].max(p[1]),
            ];
        }
        let rectangle = points.len() == 4
            && (0..4).all(|i| {
                let (p, q) = (points[i], points[(i + 1) % 4]);
                (p[0] == q[0]) != (p[1] == q[1])
            });
        let new = !self.cells[into].layers.contains_key(&key);
        let shape = if rectangle {
            size_of_val(&bounds)
        } else {
            size_of_val(points.as_slice()) + size_of_val(&bounds) + 4
        };
        self.hold(shape + if new { LAYER_BYTES } else { 0 })?;
        let layer = self.cells[into].layers.entry(key).or_default();
        if rectangle {
            layer.rects.push(bounds);
        } else {
            layer.points.extend_from_slice(&points);
            layer.ends.push(layer.points.len() as u32);
            layer.boxes.push(bounds);
        }
        Ok(())
    }

    fn finish(&mut self, into: usize, e: Element) -> Result<(), Error> {
        self.elements += 1;
        if self.elements > self.limits.elements {
            return Err(Error::TooBig("elements"));
        }
        let key = (e.layer, e.datatype);
        match e.kind {
            BOUNDARY | BOX => self.polygon(into, key, e.xy)?,
            PATH => {
                for part in outline(&e.xy, e.width, e.pathtype, e.ext) {
                    self.points += part.len() as u64;
                    if self.points > self.limits.points {
                        return Err(Error::TooBig("points"));
                    }
                    self.polygon(into, key, part)?;
                }
            }
            TEXT => {
                if let Some(&at) = e.xy.first() {
                    self.layer(key)?;
                    self.hold(size_of::<Text>() + size_of_val(&key) + e.text.len())?;
                    let cell = &mut self.cells[into];
                    cell.cell.texts.push(Text {
                        layer: 0,
                        at,
                        text: e.text.into_boxed_str(),
                    });
                    cell.text_layers.push(key);
                }
            }
            SREF | AREF => {
                if e.name.is_empty() {
                    return Err(Error::Malformed("a reference with no cell name"));
                }
                let cell = self.cell(&e.name)?;
                let mag = if e.mag.is_finite() && e.mag > 1e-9 && e.mag < 1e9 {
                    e.mag
                } else {
                    1.0
                };
                let angle = if e.angle.is_finite() { e.angle } else { 0.0 };
                let Some(&origin) = e.xy.first() else {
                    return Err(Error::Malformed("a reference with no place"));
                };
                let at = Affine::place(e.mirror, mag, angle, f64::from(origin[0]), f64::from(origin[1]));
                let mut r = Ref {
                    cell,
                    at,
                    cols: 1,
                    rows: 1,
                    col: (0.0, 0.0),
                    row: (0.0, 0.0),
                };
                if e.kind == AREF {
                    if e.xy.len() < 3 || e.cols <= 0 || e.rows <= 0 {
                        return Err(Error::Malformed("a broken array reference"));
                    }
                    r.cols = e.cols as u32;
                    r.rows = e.rows as u32;
                    let step = |p: Point, n: u32| {
                        (
                            (f64::from(p[0]) - f64::from(origin[0])) / f64::from(n),
                            (f64::from(p[1]) - f64::from(origin[1])) / f64::from(n),
                        )
                    };
                    r.col = step(e.xy[1], r.cols);
                    r.row = step(e.xy[2], r.rows);
                }
                self.hold(size_of::<Ref>())?;
                self.cells[into].cell.refs.push(r);
            }
            _ => {}
        }
        Ok(())
    }
}

fn parse(mut source: impl Read, limits: &Limits) -> Result<Library, Error> {
    let mut parser = Parser {
        limits,
        cells: Vec::new(),
        by_name: HashMap::new(),
        layers: Default::default(),
        points: 0,
        elements: 0,
        memory: 0,
    };
    let mut library = Library {
        metres_per_dbu: 1e-9,
        ..Library::default()
    };
    let mut data = Vec::with_capacity(1 << 16);
    let (mut bytes, mut records) = (0u64, 0u64);
    let mut current: Option<usize> = None;
    let mut element: Option<Element> = None;
    let mut first = true;
    loop {
        let mut head = [0u8; 4];
        source.read_exact(&mut head)?;
        let length = u16::from_be_bytes([head[0], head[1]]) as usize;
        let kind = head[2];
        if first && (kind != HEADER || length != 6) {
            return Err(Error::Malformed("no header"));
        }
        first = false;
        if length < 4 {
            return Err(Error::Malformed("a record shorter than its own head"));
        }
        bytes += length as u64;
        records += 1;
        if bytes > limits.bytes {
            return Err(Error::TooBig("bytes"));
        }
        if records > limits.records {
            return Err(Error::TooBig("records"));
        }
        data.resize(length - 4, 0);
        source.read_exact(&mut data)?;

        match kind {
            ENDLIB => break,
            LIBNAME => library.name = string(&data, NAME_BYTES),
            UNITS => {
                let metres = real8(&data, 1)?;
                if !(metres.is_finite() && metres > 1e-15 && metres < 1.0) {
                    return Err(Error::Malformed("impossible units"));
                }
                library.metres_per_dbu = metres;
            }
            BGNSTR => current = None,
            STRNAME => {
                let name = string(&data, NAME_BYTES);
                let at = parser.cell(&name)? as usize;
                if parser.cells[at].defined {
                    return Err(Error::Malformed("a cell is defined twice"));
                }
                parser.cells[at].defined = true;
                parser.cells[at].cell.missing = false;
                current = Some(at);
            }
            ENDSTR => {
                current = None;
                element = None;
            }
            BOUNDARY | PATH | SREF | AREF | TEXT | BOX | NODE => {
                element = Some(Element {
                    kind,
                    mag: 1.0,
                    ..Element::default()
                });
            }
            ENDEL => {
                if let (Some(e), Some(into)) = (element.take(), current) {
                    parser.finish(into, e)?;
                }
            }
            _ => {
                let Some(e) = element.as_mut() else { continue };
                match kind {
                    LAYER => e.layer = i16_at(&data, 0)? as u16,
                    DATATYPE | BOXTYPE | TEXTTYPE => e.datatype = i16_at(&data, 0)? as u16,
                    WIDTH => e.width = i32_of(&data)?,
                    PATHTYPE => e.pathtype = i16_at(&data, 0)?,
                    BGNEXTN => e.ext.0 = i32_of(&data)?,
                    ENDEXTN => e.ext.1 = i32_of(&data)?,
                    SNAME => e.name = string(&data, NAME_BYTES),
                    STRING => e.text = string(&data, TEXT_BYTES),
                    STRANS => e.mirror = i16_at(&data, 0)? as u16 & 0x8000 != 0,
                    MAG => e.mag = real8(&data, 0)?,
                    ANGLE => e.angle = real8(&data, 0)?,
                    COLROW => {
                        e.cols = i16_at(&data, 0)?;
                        e.rows = i16_at(&data, 1)?;
                    }
                    XY => {
                        let count = data.len() / 8;
                        if e.xy.len() + count > ELEMENT_POINTS {
                            return Err(Error::TooBig("points in one element"));
                        }
                        parser.points += count as u64;
                        if parser.points > limits.points {
                            return Err(Error::TooBig("points"));
                        }
                        for p in data.chunks_exact(8) {
                            e.xy.push([i32_of(&p[..4])?, i32_of(&p[4..])?]);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    assemble(library, parser)
}

/// Numbers the layers and works out what is under each cell, children first.
fn assemble(mut library: Library, parser: Parser<'_>) -> Result<Library, Error> {
    let limits = parser.limits;
    library.layers = parser.layers.iter().copied().collect();
    let number = |key: (u16, u16)| library.layers.binary_search(&key).map_or(0, |i| i as u32);
    let mut cells: Vec<Cell> = parser
        .cells
        .into_iter()
        .map(|b| {
            let mut cell = b.cell;
            for (text, key) in cell.texts.iter_mut().zip(b.text_layers) {
                text.layer = number(key);
            }
            cell.layers = b
                .layers
                .into_iter()
                .map(|(key, mut layer)| {
                    layer.layer = number(key);
                    layer.rects.shrink_to_fit();
                    layer.points.shrink_to_fit();
                    layer.ends.shrink_to_fit();
                    layer.boxes.shrink_to_fit();
                    layer
                })
                .collect();
            cell.refs.shrink_to_fit();
            cell
        })
        .collect();

    // Depth first with a stack of our own; meeting a cell that is still open is a cycle.
    let mut state = vec![0u8; cells.len()];
    let mut order = Vec::with_capacity(cells.len());
    let mut stack: Vec<(u32, usize)> = Vec::new();
    for start in 0..cells.len() as u32 {
        if state[start as usize] != 0 {
            continue;
        }
        state[start as usize] = 1;
        stack.push((start, 0));
        while let Some(&mut (at, ref mut next)) = stack.last_mut() {
            if let Some(r) = cells[at as usize].refs.get(*next) {
                *next += 1;
                match state[r.cell as usize] {
                    0 => {
                        state[r.cell as usize] = 1;
                        stack.push((r.cell, 0));
                    }
                    1 => return Err(Error::Cycle),
                    _ => {}
                }
            } else {
                state[at as usize] = 2;
                order.push(at as usize);
                stack.pop();
            }
        }
    }

    let mut layer_boxes = vec![Rect::EMPTY; library.layers.len()];
    let mut used: Vec<u32> = Vec::new();
    let (mut work, mut kept) = (0u64, 0u64);
    for at in order {
        let cell = &cells[at];
        let mut bbox = Rect::EMPTY;
        let mut height = 0u32;
        let mut expanded = cell.own_shapes() as u64;
        let add = |layer: u32, r: &Rect, boxes: &mut Vec<Rect>, used: &mut Vec<u32>| {
            let slot = &mut boxes[layer as usize];
            if slot.is_empty() {
                used.push(layer);
            }
            slot.join(r);
        };
        for l in &cell.layers {
            let mut own = Rect::EMPTY;
            for r in l.rects.iter().chain(&l.boxes) {
                own.add(f64::from(r[0]), f64::from(r[1]));
                own.add(f64::from(r[2]), f64::from(r[3]));
            }
            add(l.layer, &own, &mut layer_boxes, &mut used);
            bbox.join(&own);
        }
        for t in &cell.texts {
            bbox.add(f64::from(t.at[0]), f64::from(t.at[1]));
        }
        for r in &cell.refs {
            let child = &cells[r.cell as usize];
            height = height.max(child.height + 1);
            expanded = expanded.saturating_add(child.expanded.saturating_mul(u64::from(r.cols) * u64::from(r.rows)));
            let Some(inner) = child.bbox else { continue };
            // The four corner elements of an array span it.
            let corners = |r: &Ref, of: &Rect| {
                let first = r.at.rect(of);
                let mut all = first;
                for (i, j) in [(r.cols - 1, 0), (0, r.rows - 1), (r.cols - 1, r.rows - 1)] {
                    let dx = f64::from(i) * r.col.0 + f64::from(j) * r.row.0;
                    let dy = f64::from(i) * r.col.1 + f64::from(j) * r.row.1;
                    all.join(&Rect::new(first.x0 + dx, first.y0 + dy, first.x1 + dx, first.y1 + dy));
                }
                all
            };
            bbox.join(&corners(r, &inner));
            work += child.layer_boxes.len() as u64;
            if work > 50_000_000 {
                return Err(Error::TooBig("references times layers"));
            }
            for (layer, inner) in &child.layer_boxes {
                add(*layer, &corners(r, inner), &mut layer_boxes, &mut used);
            }
        }
        if height > limits.depth {
            return Err(Error::TooBig("depth"));
        }
        kept += used.len() as u64;
        if kept > 4_000_000 {
            return Err(Error::TooBig("layers in cells"));
        }
        used.sort_unstable();
        let boxes: Vec<(u32, Rect)> = used.iter().map(|&l| (l, layer_boxes[l as usize])).collect();
        for &l in &used {
            layer_boxes[l as usize] = Rect::EMPTY;
        }
        used.clear();
        let children: Vec<u32> = cell.refs.iter().map(|r| r.cell).collect();
        for child in children {
            cells[child as usize].top = false;
        }
        let cell = &mut cells[at];
        cell.bbox = (!bbox.is_empty()).then_some(bbox);
        cell.layer_boxes = boxes;
        cell.height = height;
        cell.expanded = expanded;
    }
    library.cells = cells;
    Ok(library)
}

/// The polygons a path covers: one for flush and extended ends, plus discs for round ones.
fn outline(points: &[Point], width: i32, pathtype: i16, ext: (i32, i32)) -> Vec<Vec<Point>> {
    let half = f64::from(width.unsigned_abs()) / 2.0;
    let mut line: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        let p = (f64::from(p[0]), f64::from(p[1]));
        if line.last() != Some(&p) {
            line.push(p);
        }
    }
    if half == 0.0 || line.len() < 2 {
        return Vec::new();
    }
    let (begin, end) = match pathtype {
        2 => (half, half),
        4 => (f64::from(ext.0), f64::from(ext.1)),
        _ => (0.0, 0.0),
    };
    let unit = |a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        (dx / length, dy / length)
    };
    let n = line.len();
    let first = unit(line[0], line[1]);
    let last = unit(line[n - 2], line[n - 1]);
    line[0] = (line[0].0 - first.0 * begin, line[0].1 - first.1 * begin);
    line[n - 1] = (line[n - 1].0 + last.0 * end, line[n - 1].1 + last.1 * end);

    let mut left = Vec::with_capacity(n + 2);
    let mut right = Vec::with_capacity(n + 2);
    let round = |v: (f64, f64)| [v.0.round() as i32, v.1.round() as i32];
    for i in 0..n {
        let before = if i == 0 { first } else { unit(line[i - 1], line[i]) };
        let after = if i == n - 1 { last } else { unit(line[i], line[i + 1]) };
        // A path that doubles back has no miter; it gets two corners instead.
        let along = 1.0 + before.0 * after.0 + before.1 * after.1;
        for (side, out) in [(1.0, &mut left), (-1.0, &mut right)] {
            let at = line[i];
            let n0 = (-before.1 * side, before.0 * side);
            let n1 = (-after.1 * side, after.0 * side);
            if along > 0.1 {
                let k = half / along;
                out.push(round((at.0 + (n0.0 + n1.0) * k, at.1 + (n0.1 + n1.1) * k)));
            } else {
                out.push(round((at.0 + n0.0 * half, at.1 + n0.1 * half)));
                out.push(round((at.0 + n1.0 * half, at.1 + n1.1 * half)));
            }
        }
    }
    right.reverse();
    left.extend(right);
    let mut parts = vec![left];
    if pathtype == 1 {
        for &p in points.first().into_iter().chain(points.last()) {
            let disc = (0..16)
                .map(|i| {
                    let a = f64::from(i) * std::f64::consts::TAU / 16.0;
                    round((f64::from(p[0]) + half * a.cos(), f64::from(p[1]) + half * a.sin()))
                })
                .collect();
            parts.push(disc);
        }
    }
    parts
}
