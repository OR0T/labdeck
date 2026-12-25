//! Writes GDSII, for tests and for the made-up layouts the measurements use.

/// A GDSII stream being written; `finish` ends it.
pub struct Writer {
    out: Vec<u8>,
}

pub(crate) fn to_real8(value: f64) -> [u8; 8] {
    let mut out = [0u8; 8];
    if value == 0.0 || !value.is_finite() {
        return out;
    }
    let mut v = value.abs();
    let mut exponent = 64i32;
    while v >= 1.0 {
        v /= 16.0;
        exponent += 1;
    }
    while v < 1.0 / 16.0 {
        v *= 16.0;
        exponent -= 1;
    }
    let fraction = (v * (1u64 << 56) as f64) as u64;
    out.copy_from_slice(&fraction.to_be_bytes());
    out[0] = exponent.clamp(0, 127) as u8 | if value < 0.0 { 0x80 } else { 0 };
    out
}

/// How a reference turns the cell it places.
#[derive(Clone, Copy, Default)]
pub struct Turn {
    pub mirror: bool,
    /// Zero means one.
    pub mag: f64,
    pub angle: f64,
}

impl Writer {
    /// A library with database units of `metres` and user units of a micrometre.
    pub fn new(metres: f64) -> Writer {
        let mut w = Writer { out: Vec::new() };
        w.shorts(0x00, &[600]);
        w.shorts(0x01, &[0; 12]);
        w.string(0x02, "LIB");
        let mut units = to_real8(metres / 1e-6).to_vec();
        units.extend(to_real8(metres));
        w.record(0x03, 5, &units);
        w
    }

    pub fn record(&mut self, kind: u8, data_type: u8, data: &[u8]) {
        self.out.extend((data.len() as u16 + 4).to_be_bytes());
        self.out.push(kind);
        self.out.push(data_type);
        self.out.extend(data);
    }
    fn shorts(&mut self, kind: u8, values: &[i16]) {
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_be_bytes()).collect();
        self.record(kind, 2, &data);
    }
    fn ints(&mut self, kind: u8, values: &[i32]) {
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_be_bytes()).collect();
        self.record(kind, 3, &data);
    }
    fn string(&mut self, kind: u8, text: &str) {
        let mut data = text.as_bytes().to_vec();
        if data.len() % 2 == 1 {
            data.push(0);
        }
        self.record(kind, 6, &data);
    }
    fn xy(&mut self, points: &[[i32; 2]]) {
        let flat: Vec<i32> = points.iter().flatten().copied().collect();
        // A record holds at most 8191 points.
        for chunk in flat.chunks(16000) {
            self.ints(0x10, chunk);
        }
    }
    fn turn(&mut self, turn: Turn) {
        if turn.mirror || turn.mag != 0.0 || turn.angle != 0.0 {
            self.record(0x1a, 1, &[if turn.mirror { 0x80 } else { 0 }, 0]);
            if turn.mag != 0.0 {
                self.record(0x1b, 5, &to_real8(turn.mag));
            }
            if turn.angle != 0.0 {
                self.record(0x1c, 5, &to_real8(turn.angle));
            }
        }
    }

    pub fn cell(&mut self, name: &str) {
        self.shorts(0x05, &[0; 12]);
        self.string(0x06, name);
    }
    pub fn end_cell(&mut self) {
        self.record(0x07, 0, &[]);
    }

    fn element(&mut self, kind: u8, layer: u16, type_record: u8, datatype: u16) {
        self.record(kind, 0, &[]);
        self.shorts(0x0d, &[layer as i16]);
        self.shorts(type_record, &[datatype as i16]);
    }

    /// A closed polygon; the first corner is repeated for you.
    pub fn boundary(&mut self, layer: u16, datatype: u16, points: &[[i32; 2]]) {
        self.element(0x08, layer, 0x0e, datatype);
        let mut closed = points.to_vec();
        closed.extend(points.first());
        self.xy(&closed);
        self.record(0x11, 0, &[]);
    }
    pub fn rect(&mut self, layer: u16, datatype: u16, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.boundary(layer, datatype, &[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
    }
    pub fn boxed(&mut self, layer: u16, boxtype: u16, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.element(0x2d, layer, 0x2e, boxtype);
        self.xy(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]);
        self.record(0x11, 0, &[]);
    }
    /// `ext` is the lengthening at both ends, used by path type 4.
    pub fn path(&mut self, layer: u16, datatype: u16, pathtype: i16, width: i32, ext: (i32, i32), points: &[[i32; 2]]) {
        self.element(0x09, layer, 0x0e, datatype);
        self.shorts(0x21, &[pathtype]);
        self.ints(0x0f, &[width]);
        if pathtype == 4 {
            self.ints(0x30, &[ext.0]);
            self.ints(0x31, &[ext.1]);
        }
        self.xy(points);
        self.record(0x11, 0, &[]);
    }
    pub fn text(&mut self, layer: u16, texttype: u16, at: [i32; 2], text: &str) {
        self.element(0x0c, layer, 0x16, texttype);
        self.xy(&[at]);
        self.string(0x19, text);
        self.record(0x11, 0, &[]);
    }
    pub fn sref(&mut self, name: &str, at: [i32; 2], turn: Turn) {
        self.record(0x0a, 0, &[]);
        self.string(0x12, name);
        self.turn(turn);
        self.xy(&[at]);
        self.record(0x11, 0, &[]);
    }
    /// `corners` are the origin, the point `cols` column steps away and the one `rows` row steps away.
    pub fn aref(&mut self, name: &str, cols: u16, rows: u16, corners: [[i32; 2]; 3], turn: Turn) {
        self.record(0x0b, 0, &[]);
        self.string(0x12, name);
        self.turn(turn);
        self.shorts(0x13, &[cols as i16, rows as i16]);
        self.xy(&corners);
        self.record(0x11, 0, &[]);
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.record(0x04, 0, &[]);
        self.out
    }
}
