//! Office files read for showing: docx, hwpx and pptx become a small JSON model the page draws
//! with its own elements, a workbook is kept and handed out a window of rows at a time.
//!
//! The bytes are hostile input. Only the zip's own entries are ever read, every one through a
//! limit on the bytes it really gives, XML with a DOCTYPE is refused, and nothing a relationship
//! names outside the package is opened or passed on, except the address of a plain web link.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

mod budget;
mod chart;
mod color;
mod docx;
mod hwpx;
pub mod metafile;
mod package;
mod pptx;
pub mod xlsx;
mod xml;

use std::fs::File;

use serde_json::Value;

pub use budget::{Limits, Stop};
pub use package::{media, ENTRIES_MAX, FILE_MAX, PART_MAX};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Docx,
    Hwpx,
    Pptx,
    Xlsx,
}

impl Kind {
    pub fn of(extension: &str) -> Option<Kind> {
        match extension.to_ascii_lowercase().as_str() {
            "docx" | "docm" | "dotx" => Some(Kind::Docx),
            "hwpx" => Some(Kind::Hwpx),
            "pptx" | "pptm" | "ppsx" | "potx" => Some(Kind::Pptx),
            "xlsx" | "xlsm" | "xltx" => Some(Kind::Xlsx),
            _ => None,
        }
    }
}

/// Why a file is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Broken,
    TooLarge,
    Encrypted,
    OldFormat,
}

pub enum Opened {
    Model(Value),
    Book(xlsx::Book),
}

/// A bullet drawn in Symbol or Wingdings, as the character that looks like it in an ordinary font.
pub fn bullet(mark: &str, font: Option<&str>) -> String {
    let Some(c) = mark.chars().next() else {
        return String::new();
    };
    let private = ('\u{e000}'..='\u{f8ff}').contains(&c);
    let symbols = font.is_some_and(|f| f.starts_with("Wingdings") || f == "Symbol");
    if !private && !symbols {
        return mark.to_string();
    }
    // Symbol fonts keep their characters at U+F000 as well as in the Latin range.
    match u32::from(c) & 0xff {
        0xa7 => "▪",
        0xd8 => "➢",
        0xfc => "✓",
        0x76 => "❖",
        0x71 => "❑",
        0x6e => "■",
        _ => "•",
    }
    .to_string()
}

pub fn open(file: File, kind: Kind) -> Result<Opened, Refused> {
    open_with(file, kind, &Limits::default(), Stop::default())
}

/// Reads a file within `limits`, until `stop` is set.
pub fn open_with(file: File, kind: Kind, limits: &Limits, stop: Stop) -> Result<Opened, Refused> {
    let mut package = package::Package::open(file, limits, stop)?;
    let mut model = match kind {
        Kind::Docx => docx::read(&mut package)?,
        Kind::Hwpx => hwpx::read(&mut package)?,
        Kind::Pptx => pptx::read(&mut package)?,
        Kind::Xlsx => return xlsx::read(&mut package).map(Opened::Book),
    };
    metafile::mark_undrawn(&mut package, &mut model);
    Ok(Opened::Model(model))
}
