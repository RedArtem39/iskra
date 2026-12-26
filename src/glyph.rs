//! Глифы и куски строк: общее для DirectWrite и HarfBuzz.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct GlyphKey { pub face: u16, pub glyph: u32, pub size: u32 } // size в 1/64 пикселя; face == BUILTIN: своя рамка
pub const BUILTIN: u16 = u16::MAX;

#[derive(Clone, Copy, Debug)]
pub struct Shaped { pub key: GlyphKey, pub x: f32, pub y: f32, pub col: u32 }

pub struct Bitmap { pub x: i32, pub y: i32, pub w: usize, pub h: usize, pub rgba: Vec<u8>, pub color: bool }

#[derive(Clone, PartialEq, Debug)]
pub struct Spec { pub family: String, pub size: f32, pub weight: i32, pub line: f32, pub width: f32, pub ligatures: bool, pub features: String }
/// Кусок строки с одним начертанием.
pub struct Part { pub text: Vec<u16>, pub cols: Vec<u32>, pub widths: Vec<u8>, pub bold: bool, pub italic: bool, pub builtin: Option<u32> }
