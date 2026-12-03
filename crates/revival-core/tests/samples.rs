#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The sample harness itself, and the facts we rely on about the Vigilance sample.

mod common;

use common::{find_sample, require_sample};
use std::fs;

const VIGILANCE: &str = "Vigilance 1.0.app";

#[test]
fn vigilance_is_the_known_director8_ppc_projector() {
    let Some(path) = require_sample(VIGILANCE) else {
        return;
    };
    let data = fs::read(&path).expect("read sample");
    assert_eq!(data.len(), 7_959_513, "sample size changed");
    assert_eq!(&data[..4], b"PJ01", "classic Mac projector data fork");
    assert_eq!(&data[0x10..0x1c], b"Joy!peffpwpc", "PowerPC PEF code");
    assert_eq!(
        &data[3_523_444..3_523_448],
        b"RIFX",
        "embedded movie offset"
    );
    assert_eq!(&data[3_523_452..3_523_456], b"MV93");
}

#[test]
fn find_sample_returns_first_directory_that_has_it() {
    let base = std::env::temp_dir().join(format!("revival-samples-{}", std::process::id()));
    let (a, b) = (base.join("a"), base.join("b"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(b.join("x.dir"), b"RIFX").unwrap();
    assert_eq!(
        find_sample("x.dir", &[a.clone(), b.clone()]),
        Some(b.join("x.dir"))
    );
    assert_eq!(find_sample("missing.dir", &[a, b]), None);
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn find_sample_refuses_paths_that_escape_the_sample_dirs() {
    let base = std::env::temp_dir().join(format!("revival-escape-{}", std::process::id()));
    let inner = base.join("samples");
    fs::create_dir_all(&inner).unwrap();
    fs::write(base.join("secret"), b"outside").unwrap();
    let dirs = [inner];
    assert_eq!(find_sample("../secret", &dirs), None, "parent traversal");
    let abs = base.join("secret");
    assert_eq!(
        find_sample(abs.to_str().unwrap(), &dirs),
        None,
        "absolute path"
    );
    assert_eq!(find_sample("", &dirs), None, "empty name");
    assert_eq!(find_sample("./../secret", &dirs), None, "cur-dir prefix");
    fs::remove_dir_all(&base).unwrap();
}
