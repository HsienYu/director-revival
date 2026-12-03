//! Minimal Windows BMP reader for test ground truth (uncompressed 1/4/8/24-bit).

#![allow(dead_code, clippy::unwrap_used)]

pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 3]>, // row-major, top row first
}

fn le32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

pub fn read(path: &std::path::Path) -> Rgb {
    let d = std::fs::read(path).unwrap();
    assert_eq!(&d[..2], b"BM");
    let data_off = le32(&d, 10) as usize;
    let header = le32(&d, 14) as usize;
    let width = le32(&d, 18) as usize;
    let raw_h = le32(&d, 22) as i32;
    let bpp = u16::from_le_bytes([d[28], d[29]]) as usize;
    assert_eq!(le32(&d, 30), 0, "compressed BMP not supported");
    let colors = match le32(&d, 46) {
        0 if bpp <= 8 => 1 << bpp,
        n => n as usize,
    };
    let pal: Vec<[u8; 3]> = (0..colors)
        .map(|i| {
            let p = 14 + header + i * 4;
            [d[p + 2], d[p + 1], d[p]]
        })
        .collect();
    let height = raw_h.unsigned_abs() as usize;
    let stride = (width * bpp).div_ceil(32) * 4;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let src_row = if raw_h > 0 { height - 1 - y } else { y };
        let row = &d[data_off + src_row * stride..];
        for x in 0..width {
            pixels.push(match bpp {
                24 => [row[x * 3 + 2], row[x * 3 + 1], row[x * 3]],
                8 => pal[row[x] as usize],
                4 => pal[((row[x / 2] >> (4 - 4 * (x % 2))) & 0xf) as usize],
                1 => pal[((row[x / 8] >> (7 - x % 8)) & 1) as usize],
                _ => panic!("bpp {bpp}"),
            });
        }
    }
    Rgb {
        width,
        height,
        pixels,
    }
}
