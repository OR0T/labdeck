use crate::geom::{Affine, Rect};

pub type Point = [i32; 2];

/// The shapes a cell draws on one layer, in the cell's own database units.
#[derive(Default)]
pub struct CellLayer {
    /// An index into `Library::layers`.
    pub layer: u32,
    /// Axis-parallel rectangles as `[x0, y0, x1, y1]`: most of a layout.
    pub rects: Vec<[i32; 4]>,
    /// The other polygons' corners, one polygon after another.
    pub points: Vec<Point>,
    /// Where each of those polygons ends in `points`.
    pub ends: Vec<u32>,
    /// Each of those polygons' bounding box.
    pub boxes: Vec<[i32; 4]>,
}

impl CellLayer {
    pub fn polygon(&self, i: usize) -> &[Point] {
        let from = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.points[from..self.ends[i] as usize]
    }
    pub fn len(&self) -> usize {
        self.rects.len() + self.ends.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub struct Text {
    pub layer: u32,
    pub at: Point,
    pub text: Box<str>,
}

/// A placement of one cell in another: once (SREF) or in rows and columns (AREF).
pub struct Ref {
    /// An index into `Library::cells`.
    pub cell: u32,
    /// Of the first element.
    pub at: Affine,
    pub cols: u32,
    pub rows: u32,
    /// The step from one column, and from one row, to the next, in the parent's units.
    pub col: (f64, f64),
    pub row: (f64, f64),
}

#[derive(Default)]
pub struct Cell {
    pub name: String,
    pub layers: Vec<CellLayer>,
    pub texts: Vec<Text>,
    pub refs: Vec<Ref>,
    /// Named by a reference but not defined in the file.
    pub missing: bool,
    /// Not referenced by any other cell.
    pub top: bool,

    // Worked out once the whole file is read.
    /// Of everything drawn under the cell.
    pub bbox: Option<Rect>,
    /// Of everything under the cell, one box for each layer, by layer index.
    pub layer_boxes: Vec<(u32, Rect)>,
    /// How many levels of cells are under this one.
    pub height: u32,
    /// Shapes under the cell if every reference were expanded; stops at `u64::MAX`.
    pub expanded: u64,
}

impl Cell {
    pub fn own_shapes(&self) -> usize {
        self.layers.iter().map(CellLayer::len).sum()
    }
}

#[derive(Default)]
pub struct Library {
    pub name: String,
    /// The size of one database unit.
    pub metres_per_dbu: f64,
    /// `(layer, datatype)`, in ascending order.
    pub layers: Vec<(u16, u16)>,
    pub cells: Vec<Cell>,
}

impl Library {
    /// Roughly what the library holds in memory, for the cache's budget.
    pub fn bytes(&self) -> usize {
        use std::mem::size_of;
        self.cells
            .iter()
            .map(|c| {
                size_of::<Cell>()
                    + c.name.len() * 2
                    + c.refs.capacity() * size_of::<Ref>()
                    + c.layer_boxes.capacity() * size_of::<(u32, Rect)>()
                    + c.texts.iter().map(|t| size_of::<Text>() + t.text.len()).sum::<usize>()
                    + c.layers
                        .iter()
                        .map(|l| {
                            size_of::<CellLayer>()
                                + (l.rects.capacity() + l.boxes.capacity()) * size_of::<[i32; 4]>()
                                + l.points.capacity() * size_of::<Point>()
                                + l.ends.capacity() * 4
                        })
                        .sum::<usize>()
            })
            .sum()
    }
}
