//! Output naming from untrusted names (file names, cast and member names).

/// Longest stem we produce, in bytes; leaves room for suffixes within the
/// 255-byte file name limit of common file systems.
pub const MAX_STEM_BYTES: usize = 100;

const WINDOWS_DEVICES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Turn an untrusted name into a single, visible, portable path component.
///
/// Path separators, characters Windows forbids (`<>:"|?*`) and invisible
/// characters ([`crate::text::is_invisible`]) become `_`; leading dots are removed
/// (no hidden files, no `.`/`..`); Windows device names (`CON`, `NUL`, ...)
/// get a `_` appended; the result is cut to [`MAX_STEM_BYTES`] on a character
/// boundary. An empty result becomes `movie`.
pub fn safe_file_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            let forbidden = matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*');
            if forbidden || crate::text::is_invisible(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches(['.', '_']).trim();
    let mut out = String::new();
    for c in trimmed.chars() {
        if out.len() + c.len_utf8() > MAX_STEM_BYTES - 1 {
            break;
        }
        out.push(c);
    }
    let mut out = out.trim_end().trim_end_matches('.').to_owned();
    if out.is_empty() {
        return "movie".to_owned();
    }
    let base_len = out.find('.').unwrap_or(out.len());
    if WINDOWS_DEVICES
        .iter()
        .any(|d| d.eq_ignore_ascii_case(&out[..base_len]))
    {
        out.insert(base_len, '_');
    }
    out
}
