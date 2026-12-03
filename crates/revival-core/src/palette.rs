//! Director's built-in palettes, as Director itself renders them.
//!
//! The tables are generated from Director-made test data (see
//! `examples/gen_palettes.rs`); ids follow the stored value minus one:
//! -1 System Mac, -2 Rainbow, -3 Grayscale, -4 Pastels, -5 Vivid, -6 NTSC,
//! -7 Metallic, -8 VGA, -101 System Win (Director 4), -102 System Win.

#[path = "palette_tables.rs"]
mod tables;

/// Every built-in palette: (id, depth in bits, colours).
pub static BUILTIN: &[(i16, u8, &[[u8; 3]])] = tables::TABLES;

/// The colours of built-in palette `id` at `depth` bits, if known.
pub fn builtin(id: i16, depth: u8) -> Option<&'static [[u8; 3]]> {
    BUILTIN
        .iter()
        .find(|&&(i, d, _)| i == id && d == depth)
        .map(|&(_, _, c)| c)
}
