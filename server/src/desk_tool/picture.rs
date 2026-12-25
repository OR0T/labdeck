//! Pictures of one program's windows, painted together as they lie on the screen.

use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::time::Instant;

use x11rb::protocol::composite::ConnectionExt as _;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
use x11rb::connection::Connection;

use super::x::{Kind, Session, Win, Windows, X};
use super::{Stop, R};

/// Models see a picture smaller beyond this, and their coordinates would no longer be ours.
const LONGEST: u32 = 2000;
const KEPT: usize = 50;
/// The side of the squares by which a place is compared with the picture.
const TILE: i32 = 8;

#[derive(Clone)]
pub struct Picture {
    pub id: u32,
    pub program: u32,
    pub path: PathBuf,
    /// Where on the screen its corner is, and its size there.
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    /// Its own size.
    pub width: u32,
    pub height: u32,
    /// The windows in it, bottom to top.
    pub windows: Vec<Win>,
    pub hash: u64,
    /// It shows nothing from before this.
    pub at: Instant,
    session: Session,
    /// All windows of the program, also those not shown.
    all: Vec<Win>,
    /// The window that text and keys go to when none is named: the one its asker used last.
    pub typing: Option<u32>,
    /// A click was refused here because the place had changed. When it has changed again, it
    /// moves by itself, and the click is sent.
    pub moving: Option<(i32, i32)>,
    tiles: Vec<u64>,
}

impl Picture {
    /// The place on the screen of a point of the picture.
    pub fn on_screen(&self, x: i32, y: i32) -> R<(i32, i32)> {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return Err(Stop::new(format!("{x},{y} is outside picture {} ({}x{})", self.id, self.width, self.height)));
        }
        let scaled = |at: i32, own: u32, real: u32| ((2 * i64::from(at) + 1) * i64::from(real) / (2 * i64::from(own))) as i32;
        Ok((self.x + scaled(x, self.width, self.w), self.y + scaled(y, self.height, self.h)))
    }

    /// The other way round: left, top, width and height of a window in the picture.
    pub fn place(&self, window: &Win) -> (i32, i32, u32, u32) {
        let (sx, sy) = (f64::from(self.width) / f64::from(self.w), f64::from(self.height) / f64::from(self.h));
        let part = |v: f64| v.round() as i32;
        (part(f64::from(window.x - self.x) * sx), part(f64::from(window.y - self.y) * sy), part(f64::from(window.w) * sx) as u32, part(f64::from(window.h) * sy) as u32)
    }

    pub fn top_at(&self, x: i32, y: i32) -> Option<&Win> {
        self.windows.iter().rev().find(|w| w.covers(x, y))
    }

    /// Whether the program still has the windows, dialogs and menus it had, with their numbers.
    /// A tooltip comes and goes by itself and gets no input.
    pub fn holds(&self, now: &Windows) -> bool {
        fn known<'a>(windows: impl Iterator<Item = &'a Win>) -> Vec<(u32, u32, Kind, bool, bool)> {
            let mut known: Vec<_> = windows.filter(|w| w.kind != Kind::Tip).map(|w| (w.id, w.wid, w.kind, w.modal, w.minimised)).collect();
            known.sort_by_key(|(id, ..)| *id);
            known
        }
        self.session == now.session && known(self.all.iter()) == known(now.of(self.program))
    }

    /// Whether the squares round a point of the screen look as in the picture.
    pub fn same_at(&self, x: &X, windows: &Windows, sx: i32, sy: i32) -> bool {
        let first = |at: i32, start: i32| ((at - start) / TILE - 1).max(0);
        let (column, row) = (first(sx, self.x), first(sy, self.y));
        let area = Area { x: self.x + column * TILE, y: self.y + row * TILE, w: 3 * TILE as u32, h: 3 * TILE as u32 };
        let area = Area { w: area.w.min((self.x + self.w as i32 - area.x) as u32), h: area.h.min((self.y + self.h as i32 - area.y) as u32), ..area };
        let shown: Vec<Win> = windows.of(self.program).filter(|w| w.shown).cloned().collect();
        let now = tiles(&paint(x, &shown, &area), area.w);
        let wide = self.w.div_ceil(TILE as u32) as usize;
        let across = area.w.div_ceil(TILE as u32) as usize;
        now.iter().enumerate().all(|(i, tile)| self.tiles.get((row as usize + i / across) * wide + column as usize + i % across) == Some(tile))
    }
}

/// A part of the screen.
struct Area {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}

/// What the windows show in a part of the screen, the later ones over the earlier: three bytes a
/// pixel. One that closes meanwhile is left grey.
fn paint(x: &X, windows: &[Win], area: &Area) -> Vec<u8> {
    let mut rgb = vec![0x80u8; area.w as usize * area.h as usize * 3];
    for window in windows {
        let (left, top) = (area.x.max(window.x), area.y.max(window.y));
        let (right, bottom) = ((area.x + area.w as i32).min(window.x + window.w as i32), (area.y + area.h as i32).min(window.y + window.h as i32));
        if left >= right || top >= bottom {
            continue;
        }
        let part = Area { x: left - window.x, y: top - window.y, w: (right - left) as u32, h: (bottom - top) as u32 };
        let Ok(pixels) = pixels(x, window, &part) else { continue };
        for (row, line) in pixels.chunks_exact(part.w as usize * 4).enumerate() {
            let start = (((top - area.y) as usize + row) * area.w as usize + (left - area.x) as usize) * 3;
            for (to, from) in rgb[start..start + part.w as usize * 3].chunks_exact_mut(3).zip(line.chunks_exact(4)) {
                to.copy_from_slice(&[from[2], from[1], from[0]]);
            }
        }
    }
    rgb
}

/// A number for what each square of a picture shows, row by row.
fn tiles(rgb: &[u8], w: u32) -> Vec<u64> {
    let (w, side) = (w as usize * 3, TILE as usize);
    let mut tiles = Vec::new();
    for rows in rgb.chunks(w * side) {
        let first = tiles.len();
        tiles.resize_with(first + w.div_ceil(side * 3), DefaultHasher::new);
        for line in rows.chunks(w) {
            for (tile, part) in tiles[first..].iter_mut().zip(line.chunks(side * 3)) {
                tile.write(part);
            }
        }
    }
    tiles.iter().map(Hasher::finish).collect()
}

/// The last pictures taken, so an action can say which one it means.
pub struct Pictures {
    folder: PathBuf,
    next: u32,
    list: VecDeque<Picture>,
}

impl Pictures {
    /// Numbers go on after those in the folder: one picture's number never names another.
    pub fn new(folder: PathBuf) -> Pictures {
        Pictures { next: next_number(&folder), folder, list: VecDeque::new() }
    }

    pub fn get(&self, id: u32) -> Option<&Picture> {
        self.list.iter().find(|p| p.id == id)
    }

    pub fn last_of(&self, program: u32) -> Option<&Picture> {
        self.list.iter().rev().find(|p| p.program == program)
    }

    /// Its asker's text and keys go to this window from now on.
    pub fn types_into(&mut self, id: u32, window: u32) {
        if let Some(picture) = self.list.iter_mut().find(|p| p.id == id) {
            picture.typing = Some(window);
        }
    }

    /// Nothing more is done on this one.
    pub fn forget(&mut self, id: u32) {
        self.list.retain(|p| p.id != id);
    }

    /// Paints the program's windows and keeps the picture.
    pub fn take(&mut self, x: &X, windows: &Windows, program: u32, typing: Option<u32>, moving: Option<(i32, i32)>) -> R<&Picture> {
        let shown: Vec<Win> = windows.of(program).filter(|w| w.shown).cloned().collect();
        let left = shown.iter().map(|w| w.x).min().ok_or_else(|| Stop::new("the program has no window to see"))?;
        let top = shown.iter().map(|w| w.y).min().unwrap_or(0);
        let w = shown.iter().map(|w| w.x + w.w as i32).max().unwrap_or(0).abs_diff(left);
        let h = shown.iter().map(|w| w.y + w.h as i32).max().unwrap_or(0).abs_diff(top);
        let rgb = paint(x, &shown, &Area { x: left, y: top, w, h });
        let tiles = tiles(&rgb, w);
        let mut hasher = DefaultHasher::new();
        hasher.write(&rgb);
        let (width, height, rgb) = smaller(rgb, w, h);
        std::fs::create_dir_all(&self.folder)?;
        let id = self.next;
        let path = self.folder.join(format!("{id}.png"));
        write(&path, width, height, &rgb)?;
        self.next += 1;
        self.list.push_back(Picture {
            id,
            program,
            path,
            x: left,
            y: top,
            w,
            h,
            width,
            height,
            windows: shown,
            hash: hasher.finish(),
            at: windows.at,
            session: windows.session.clone(),
            all: windows.of(program).cloned().collect(),
            typing,
            moving,
            tiles,
        });
        if self.list.len() > KEPT {
            self.list.pop_front();
        }
        keep_last(&self.folder);
        Ok(self.list.back().expect("just added"))
    }
}

/// The numbered files of a folder, oldest first.
fn files(folder: &Path) -> Vec<(u32, PathBuf)> {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.path().file_stem()?.to_str()?.parse().ok()?, entry.path())))
        .collect();
    files.sort();
    files
}

/// The number for a new file in the folder.
pub fn next_number(folder: &Path) -> u32 {
    files(folder).last().map_or(1, |(id, _)| id + 1)
}

pub fn keep_last(folder: &Path) {
    let files = files(folder);
    for (_, path) in &files[..files.len().saturating_sub(KEPT)] {
        let _ = std::fs::remove_file(path);
    }
}

/// What a part of a window shows, also where others cover it: four bytes a pixel, blue first.
fn pixels(x: &X, window: &Win, part: &Area) -> R<Vec<u8>> {
    let geometry = x.c.get_geometry(window.id)?.reply()?;
    if (u32::from(geometry.width), u32::from(geometry.height)) != (window.w, window.h) || geometry.depth < 24 {
        return Err(Stop::new("the window changed"));
    }
    let pixmap = x.c.generate_id()?;
    x.c.composite_name_window_pixmap(window.id, pixmap)?.check()?;
    let border = geometry.border_width as i16;
    // In strips, so that a large window stays below the longest answer.
    let strip = (16 * 1024 * 1024 / (part.w * 4)).clamp(1, part.h);
    let mut data = Vec::with_capacity((part.w * part.h * 4) as usize);
    let mut read = Ok(());
    for y in (0..part.h).step_by(strip as usize) {
        let image = x.c.get_image(ImageFormat::Z_PIXMAP, pixmap, border + part.x as i16, border + (part.y + y as i32) as i16, part.w as u16, strip.min(part.h - y) as u16, !0)?.reply();
        match image {
            Ok(image) => data.extend(image.data),
            Err(e) => {
                read = Err(e.into());
                break;
            }
        }
    }
    x.c.free_pixmap(pixmap)?;
    read.map(|()| data)
}

/// The picture brought down to the longest side allowed: each pixel the mean of those it stands for.
fn smaller(rgb: Vec<u8>, w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let longest = w.max(h);
    if longest <= LONGEST {
        return (w, h, rgb);
    }
    let (width, height) = ((w * LONGEST / longest).max(1), (h * LONGEST / longest).max(1));
    let mut out = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        let rows = y * h / height..((y + 1) * h).div_ceil(height);
        for x in 0..width {
            let columns = x * w / width..((x + 1) * w).div_ceil(width);
            let mut sum = [0u32; 3];
            for row in rows.clone() {
                let line = (row * w) as usize;
                for pixel in rgb[(line + columns.start as usize) * 3..(line + columns.end as usize) * 3].chunks_exact(3) {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*value);
                    }
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            out.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    (width, height, out)
}

fn write(path: &Path, width: u32, height: u32, rgb: &[u8]) -> R<()> {
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(super::private_file(path)?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgb)?;
    writer.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32) -> Picture {
        let (width, height, _) = smaller(vec![0; (w * h * 3) as usize], w, h);
        Picture {
            id: 1,
            program: 1,
            path: PathBuf::new(),
            x: -10,
            y: 20,
            w,
            h,
            width,
            height,
            windows: vec![],
            hash: 0,
            at: Instant::now(),
            session: [None, None],
            all: vec![],
            typing: None,
            moving: None,
            tiles: vec![],
        }
    }

    #[test]
    fn a_point_of_a_scaled_picture_is_the_middle_of_what_it_shows() {
        let same = picture(800, 600);
        assert_eq!(same.on_screen(0, 599).unwrap(), (-10, 619));
        assert!(same.on_screen(800, 0).is_err() && same.on_screen(-1, 0).is_err());
        let half = picture(4000, 1000);
        assert_eq!((half.width, half.height), (2000, 500));
        assert_eq!(half.on_screen(0, 0).unwrap(), (-9, 21));
        assert_eq!(half.on_screen(1999, 499).unwrap(), (3989, 1019));
    }

    #[test]
    fn a_smaller_picture_has_the_mean_colour() {
        let line: Vec<u8> = (0..4000).flat_map(|x| if x % 2 == 0 { [0, 0, 0] } else { [200, 100, 50] }).collect();
        let (width, height, out) = smaller(line, 4000, 1);
        assert_eq!((width, height), (2000, 1));
        assert!(out.chunks_exact(3).all(|p| p == [100, 50, 25]));
    }
}
