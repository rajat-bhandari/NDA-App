//! The two embedded fonts and their measurements.

use std::sync::OnceLock;
use ttf_parser::{Face, GlyphId};

pub static DATA: [&[u8]; 2] = [
    include_bytes!("../assets/LiberationSerif-Regular.ttf"),
    include_bytes!("../assets/LiberationSerif-Bold.ttf"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Regular = 0,
    Bold = 1,
}

pub fn face(font: Font) -> &'static Face<'static> {
    static FACES: OnceLock<[Face<'static>; 2]> = OnceLock::new();
    &FACES.get_or_init(|| DATA.map(|d| Face::parse(d, 0).expect("built-in font")))[font as usize]
}

pub fn has_glyph(c: char) -> bool {
    [Font::Regular, Font::Bold].iter().all(|&f| face(f).glyph_index(c).is_some())
}

pub fn glyph(font: Font, c: char) -> GlyphId {
    face(font).glyph_index(c).unwrap_or(GlyphId(0))
}

/// Width of a text in points at the given size.
pub fn width(font: Font, size: f32, text: &str) -> f32 {
    let f = face(font);
    let units: u32 = text.chars().map(|c| f.glyph_hor_advance(glyph(font, c)).unwrap_or(0) as u32).sum();
    units as f32 * size / f.units_per_em() as f32
}
