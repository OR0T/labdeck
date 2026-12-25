//! Points, boxes and the affine placements of one cell in another.

/// A box; `x0 > x1` means empty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub const EMPTY: Rect = Rect {
        x0: f64::INFINITY,
        y0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y1: f64::NEG_INFINITY,
    };

    pub fn new(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }
    pub fn is_empty(&self) -> bool {
        self.x0 > self.x1 || self.y0 > self.y1
    }
    pub fn add(&mut self, x: f64, y: f64) {
        self.x0 = self.x0.min(x);
        self.y0 = self.y0.min(y);
        self.x1 = self.x1.max(x);
        self.y1 = self.y1.max(y);
    }
    pub fn join(&mut self, other: &Rect) {
        if !other.is_empty() {
            self.add(other.x0, other.y0);
            self.add(other.x1, other.y1);
        }
    }
    pub fn meets(&self, other: &Rect) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1 && self.y0 <= other.y1 && other.y0 <= self.y1
    }
    /// The longer side.
    pub fn size(&self) -> f64 {
        (self.x1 - self.x0).max(self.y1 - self.y0)
    }
}

/// `x' = a x + c y + tx`, `y' = b x + d y + ty`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Affine {
    pub const ONE: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// GDSII's order: mirror about the x axis, magnify, turn counterclockwise, then move.
    pub fn place(mirror: bool, mag: f64, degrees: f64, x: f64, y: f64) -> Affine {
        let turn = degrees.rem_euclid(360.0);
        // Right angles are exact: sin and cos of them are not.
        let (sin, cos) = if turn == 0.0 {
            (0.0, 1.0)
        } else if turn == 90.0 {
            (1.0, 0.0)
        } else if turn == 180.0 {
            (0.0, -1.0)
        } else if turn == 270.0 {
            (-1.0, 0.0)
        } else {
            turn.to_radians().sin_cos()
        };
        let flip = if mirror { -1.0 } else { 1.0 };
        Affine {
            a: mag * cos,
            b: mag * sin,
            c: -mag * sin * flip,
            d: mag * cos * flip,
            tx: x,
            ty: y,
        }
    }

    pub fn point(&self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y + self.tx, self.b * x + self.d * y + self.ty)
    }

    /// `inner` first, then `self`.
    pub fn then(&self, inner: &Affine) -> Affine {
        let (tx, ty) = self.point(inner.tx, inner.ty);
        Affine {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            tx,
            ty,
        }
    }

    pub fn rect(&self, r: &Rect) -> Rect {
        if r.is_empty() {
            return Rect::EMPTY;
        }
        let mut out = Rect::EMPTY;
        for (x, y) in [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)] {
            let (x, y) = self.point(x, y);
            out.add(x, y);
        }
        out
    }

    /// How much it stretches lengths.
    pub fn scale(&self) -> f64 {
        self.a.hypot(self.b)
    }
}
