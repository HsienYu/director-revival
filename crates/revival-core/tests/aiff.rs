#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! AIFF and AIFF-C (uncompressed) to WAV, for linked sounds.

use revival_core::sound::aiff_to_wav;

/// 80-bit IEEE extended for a whole number rate.
fn extended(rate: u32) -> [u8; 10] {
    let mut out = [0u8; 10];
    if rate == 0 {
        return out;
    }
    let shift = 31 - rate.leading_zeros();
    let exp = 16383 + shift;
    out[0..2].copy_from_slice(&(exp as u16).to_be_bytes());
    let mant = (u64::from(rate)) << (63 - shift);
    out[2..10].copy_from_slice(&mant.to_be_bytes());
    out
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut c = id.to_vec();
    c.extend_from_slice(&(body.len() as u32).to_be_bytes());
    c.extend_from_slice(body);
    if body.len() % 2 == 1 {
        c.push(0);
    }
    c
}

fn aiff(form: &[u8; 4], comm: &[u8], samples: &[u8], extra_first: Option<Vec<u8>>) -> Vec<u8> {
    let mut ssnd = vec![0u8; 8];
    ssnd.extend_from_slice(samples);
    let mut body = form.to_vec();
    if let Some(e) = extra_first {
        body.extend(e);
    }
    body.extend(chunk(b"COMM", comm));
    body.extend(chunk(b"SSND", &ssnd));
    let mut out = b"FORM".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend(body);
    out
}

fn comm(
    channels: u16,
    frames: u32,
    bits: u16,
    rate: u32,
    compression: Option<&[u8; 4]>,
) -> Vec<u8> {
    let mut c = Vec::new();
    c.extend_from_slice(&channels.to_be_bytes());
    c.extend_from_slice(&frames.to_be_bytes());
    c.extend_from_slice(&bits.to_be_bytes());
    c.extend_from_slice(&extended(rate));
    if let Some(t) = compression {
        c.extend_from_slice(t);
        c.extend_from_slice(&[0, 0]); // empty name, padded
    }
    c
}

fn le16(w: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([w[at], w[at + 1]])
}
fn le32(w: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([w[at], w[at + 1], w[at + 2], w[at + 3]])
}

#[test]
fn sixteen_bit_big_endian_becomes_little_endian_wav() {
    let a = aiff(
        b"AIFF",
        &comm(1, 2, 16, 22050, None),
        &[0x12, 0x34, 0xAB, 0xCD],
        None,
    );
    let w = aiff_to_wav(&a).unwrap();
    assert_eq!(&w[0..4], b"RIFF");
    assert_eq!(le16(&w, 22), 1, "channels");
    assert_eq!(le32(&w, 24), 22050, "rate");
    assert_eq!(le16(&w, 34), 16, "bits");
    assert_eq!(le32(&w, 40), 4, "data length");
    assert_eq!(&w[44..], &[0x34, 0x12, 0xCD, 0xAB]);
}

#[test]
fn eight_bit_signed_becomes_unsigned() {
    let a = aiff(b"AIFF", &comm(2, 1, 8, 11025, None), &[0x00, 0x80], None);
    let w = aiff_to_wav(&a).unwrap();
    assert_eq!(le16(&w, 22), 2);
    assert_eq!(&w[44..], &[0x80, 0x00]);
}

#[test]
fn aiff_c_none_and_sowt_are_accepted_others_refused() {
    let none = aiff(
        b"AIFC",
        &comm(1, 1, 16, 44100, Some(b"NONE")),
        &[0x01, 0x02],
        None,
    );
    assert_eq!(&aiff_to_wav(&none).unwrap()[44..], &[0x02, 0x01]);
    let sowt = aiff(
        b"AIFC",
        &comm(1, 1, 16, 44100, Some(b"sowt")),
        &[0x01, 0x02],
        None,
    );
    assert_eq!(
        &aiff_to_wav(&sowt).unwrap()[44..],
        &[0x01, 0x02],
        "already little-endian"
    );
    for t in [b"ima4", b"MAC3", b"ulaw", b"fl32"] {
        let a = aiff(b"AIFC", &comm(1, 1, 16, 44100, Some(t)), &[0, 0], None);
        let e = aiff_to_wav(&a).unwrap_err().to_string();
        assert!(e.contains(std::str::from_utf8(t).unwrap()), "{e}");
    }
}

#[test]
fn chunks_before_comm_and_odd_padding_are_skipped() {
    let a = aiff(
        b"AIFF",
        &comm(1, 1, 16, 8000, None),
        &[0x01, 0x02],
        Some(chunk(b"NAME", b"abc")),
    );
    assert_eq!(&aiff_to_wav(&a).unwrap()[44..], &[0x02, 0x01]);
}

#[test]
fn fewer_samples_than_declared_uses_what_is_there() {
    let a = aiff(
        b"AIFF",
        &comm(1, 1_000_000, 16, 8000, None),
        &[0x01, 0x02, 0x03, 0x04],
        None,
    );
    assert_eq!(le32(&aiff_to_wav(&a).unwrap(), 40), 4);
}

#[test]
fn hostile_or_broken_files_are_refused_not_panicking() {
    let good = aiff(b"AIFF", &comm(1, 2, 16, 22050, None), &[1, 2, 3, 4], None);
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("not a form", b"RIFF\0\0\0\x04WAVE".to_vec()),
        (
            "wrong form type",
            aiff(b"8SVX", &comm(1, 1, 16, 8000, None), &[0, 0], None),
        ),
        (
            "zero channels",
            aiff(b"AIFF", &comm(0, 1, 16, 8000, None), &[0, 0], None),
        ),
        (
            "bits 0",
            aiff(b"AIFF", &comm(1, 1, 0, 8000, None), &[0, 0], None),
        ),
        (
            "bits 33",
            aiff(b"AIFF", &comm(1, 1, 33, 8000, None), &[0; 8], None),
        ),
        (
            "rate 0",
            aiff(b"AIFF", &comm(1, 1, 16, 0, None), &[0, 0], None),
        ),
    ];
    // truncated anywhere before the first complete sample (the last 4 bytes
    // are the two 16-bit samples; cut inside them, what is left is kept)
    for n in 0..good.len() - 2 {
        cases.push(("truncated", good[..n].to_vec()));
    }
    for n in good.len() - 2..good.len() {
        let w = aiff_to_wav(&good[..n]).unwrap();
        assert!(
            le32(&w, 40) <= 2,
            "truncated in the samples keeps only whole samples"
        );
    }
    // a chunk length that points far past the end
    let mut huge = good.clone();
    let at = 12 + 4; // COMM length field
    huge[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    cases.push(("huge chunk length", huge));
    // an extended rate that is infinite / not a number
    let mut inf = comm(1, 1, 16, 8000, None);
    inf[8..18].copy_from_slice(&[0x7F, 0xFF, 0x80, 0, 0, 0, 0, 0, 0, 0]);
    cases.push(("infinite rate", aiff(b"AIFF", &inf, &[0, 0], None)));
    for (what, data) in cases {
        assert!(
            aiff_to_wav(&data).is_err(),
            "{what} ({} bytes) should be refused",
            data.len()
        );
    }
}

mod common;

#[test]
fn le_papillons_sounds_convert_with_their_full_length() {
    let Some(p) = common::require_sample("Multilingue/DATA/SONS/00_Prologue.aif") else {
        return;
    };
    let w = aiff_to_wav(&std::fs::read(p).unwrap()).unwrap();
    let (rate, channels, bits, len) = (le32(&w, 24), le16(&w, 22), le16(&w, 34), le32(&w, 40));
    assert_eq!((rate, channels, bits), (22050, 1, 16));
    let secs = f64::from(len) / f64::from(rate * u32::from(channels) * u32::from(bits / 8));
    // afinfo: 73.558322 s
    assert!((secs - 73.558).abs() < 0.01, "{secs}");
}

#[test]
fn every_le_papillon_aiff_converts() {
    let Some(data) = common::require_sample("Multilingue/DATA") else {
        return;
    };
    let mut n = 0;
    for dir in std::fs::read_dir(&data).unwrap().flatten() {
        let Ok(files) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for f in files.flatten() {
            if f.path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("aif"))
            {
                aiff_to_wav(&std::fs::read(f.path()).unwrap())
                    .unwrap_or_else(|e| panic!("{}: {e}", f.path().display()));
                n += 1;
            }
        }
    }
    assert!(n >= 40, "{n} AIFF files");
    eprintln!("{n} AIFF files converted");
}
