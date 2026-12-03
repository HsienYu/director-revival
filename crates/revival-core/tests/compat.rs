#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! Whether a work should run in Director Revival's player: the Xtras and
//! linked media it uses, each with a support status.

mod common;

use revival_core::compat::{Status, assess, xtra_name};
use revival_core::controls::Script;

#[test]
fn the_xtra_name_is_read_from_member_data() {
    let mut d = vec![0, 0, 0, 0x0e];
    d.extend_from_slice(b"quickTimeMedia");
    d.extend_from_slice(&[0; 20]);
    assert_eq!(xtra_name(&d).as_deref(), Some("quickTimeMedia"));
    // hostile lengths never panic
    assert_eq!(xtra_name(&[0xff, 0xff, 0xff, 0xff, b'a']), None);
    assert_eq!(xtra_name(&[0, 0, 0]), None);
    assert_eq!(xtra_name(&[0, 0, 0, 0]), None);
    let mut bad = vec![0, 0, 0, 3];
    bad.extend_from_slice(&[0xff, 0xfe, 0x00]);
    assert_eq!(xtra_name(&bad), None, "not a printable name");
}

#[test]
fn asset_and_scripting_xtras_get_a_status() {
    let assets = vec![
        "quickTimeMedia".to_owned(),
        "flashComponent".to_owned(),
        "quickTimeMedia".to_owned(),
        "mysteryXtra".to_owned(),
    ];
    let scripts = vec![Script::from_path(
        "m/casts/Internal/MovieScript 1.ls",
        "on startMovie\n  gFile = new(xtra \"FileIO\")\n  x = xtra(\"BuddyAPI\")\n  y = new(xtra \"Unknown Xtra\")\nend\n",
    )];
    let r = assess(&assets, &scripts, 0);
    let find = |n: &str| {
        r.items
            .iter()
            .find(|i| i.name.eq_ignore_ascii_case(n))
            .unwrap_or_else(|| panic!("{n}: {:?}", r.items))
    };
    assert_eq!(find("quickTimeMedia").status, Status::Supported);
    assert_eq!(find("quickTimeMedia").uses, 2);
    assert_eq!(
        find("flashComponent").status,
        Status::NotSupported,
        "Flash is off in this player"
    );
    assert_eq!(find("FileIO").status, Status::Partial);
    assert_eq!(find("BuddyAPI").status, Status::Partial);
    assert_eq!(find("Unknown Xtra").status, Status::Unknown);
    assert_eq!(find("mysteryXtra").status, Status::Unknown);
    assert!(r.summary().contains("not supported"), "{}", r.summary());
}

#[test]
fn missing_linked_media_is_reported() {
    let r = assess(&[], &[], 3);
    assert!(
        r.items
            .iter()
            .any(|i| i.status == Status::NotSupported && i.name.contains("linked")),
        "{:?}",
        r.items
    );
    let ok = assess(&[], &[], 0);
    assert!(
        ok.summary()
            .starts_with("Everything this movie uses is supported"),
        "{}",
        ok.summary()
    );
    assert!(ok.to_json().contains("\"items\": ["));
}

#[test]
fn controls_read_as_plain_grouped_lines() {
    use revival_core::controls::analyse;
    let s = |p: &str, src: &str| Script::from_path(p, src);
    let scripts = vec![
        s(
            "m/casts/Internal/BehaviorScript 38 - GoD.ls",
            "on mouseUp me\n  go(1, \"Titre\")\n  go(\"D\")\nend\n",
        ),
        s(
            "m/casts/Internal/BehaviorScript 39 - GoE.ls",
            "on mouseUp me\n  go(1, \"Titre\")\n  go(\"E\")\nend\n",
        ),
        s(
            "m/casts/Internal/BehaviorScript 8 - scroll 1.ls",
            "on mouseDown me\n  member(\"credits\").scrollByLine(1)\nend\n",
        ),
        s(
            "m/casts/Internal/BehaviorScript 1 - colorChange.ls",
            "on mouseEnter me\n  sprite(1).color = rgb(255,0,0)\nend\non mouseLeave me\n  sprite(1).color = rgb(0,0,0)\nend\n",
        ),
        s(
            "m/casts/Internal/MovieScript 6.ls",
            "on keyDown\n  if the key = \"f\" then gLangue = \"f\"\nend\n",
        ),
    ];
    let lines = analyse(&scripts, &[]).lines();
    let text = lines.join("\n");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Click") && l.contains("2 items") && l.contains("Titre")),
        "{text}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Press") && l.contains("scroll")),
        "{text}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("Pointer over")),
        "{text}"
    );
    assert!(lines.iter().any(|l| l.starts_with("Key f")), "{text}");
    assert!(lines.len() <= 8, "grouped: {text}");
}

#[test]
fn le_papillon_menu_flags_its_flash_text_inputs() {
    use revival_core::decompiler::Decompiler;
    let Some(root) = common::require_sample("Multilingue") else {
        return;
    };
    let Some(bin) = common::projectorrays() else {
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let out = std::env::temp_dir().join(format!("revival-compat-{}-{nanos}", std::process::id()));
    let req = revival_core::pipeline::ProjectRequest {
        root: &root,
        title: None,
        out_dir: &out,
        options: Default::default(),
        decompiler: Some(Decompiler::new(bin)),
        linking: Some(Default::default()),
    };
    let summary = revival_core::pipeline::export_project(&req).unwrap();
    let menu = summary.movies.iter().find(|m| m.label == "Menu").unwrap();
    let c = menu.compat.as_ref().unwrap();
    assert!(
        c.items
            .iter()
            .any(|i| i.name == "flashComponent" && i.status == Status::NotSupported),
        "{:?}",
        c.items
    );
    let papillon = summary
        .movies
        .iter()
        .find(|m| m.label == "Papillon")
        .unwrap();
    let p = papillon.compat.as_ref().unwrap();
    assert!(
        p.items
            .iter()
            .any(|i| i.name == "quickTimeMedia" && i.status == Status::Supported),
        "{:?}",
        p.items
    );
    assert!(out.join("Menu/compat.json").is_file());
    eprintln!("Menu: {}\nPapillon: {}", c.summary(), p.summary());
}

#[test]
fn a_flood_of_distinct_xtra_names_is_capped_and_fast() {
    // a hostile movie: many members each naming a different Xtra
    let assets: Vec<String> = (0..200_000).map(|i| format!("x{i}")).collect();
    let src: String = (0..50_000)
        .map(|i| format!("y{i} = xtra(\"s{i}\")\n"))
        .collect();
    let scripts = vec![Script::from_path(
        "m/casts/Internal/MovieScript 1.ls",
        &format!("on startMovie\n{src}end\n"),
    )];
    let t = std::time::Instant::now();
    let r = assess(&assets, &scripts, 0);
    assert!(t.elapsed().as_secs_f64() < 2.0, "took {:?}", t.elapsed());
    assert!(r.items.len() <= 200, "capped: {}", r.items.len());
    assert!(r.dropped > 0, "the cut is counted");
}

#[test]
fn a_flood_of_unknown_names_cannot_hide_a_known_problem() {
    // 500 unknown names first, then an Xtra the player cannot play
    let mut assets: Vec<String> = (0..500).map(|i| format!("junk{i}")).collect();
    assets.push("flashComponent".into());
    let r = assess(&assets, &[], 0);
    assert!(
        r.items
            .iter()
            .any(|i| i.name == "flashComponent" && i.status == Status::NotSupported),
        "a known problem is always listed"
    );
    assert!(r.dropped > 0, "the overflow is counted");
    assert!(
        !r.items.iter().any(|i| i.name.contains("more")),
        "no pseudo item in the list"
    );
    assert!(
        r.summary().contains("not supported: flashComponent"),
        "{}",
        r.summary()
    );
    assert!(r.summary().contains("more unknown"), "{}", r.summary());
    assert!(
        r.to_json().contains("\"dropped\": "),
        "{}",
        &r.to_json()[..200]
    );
}

#[test]
fn spelling_variants_of_a_known_xtra_are_one_item_and_the_list_is_bounded() {
    // the same Xtra written many ways is one entry
    let src =
        "on x\n  a = xtra(\"FileIO\")\n  b = xtra(\"File IO\")\n  c = xtra(\"FILE IO\")\nend\n";
    let r = assess(&[], &[Script::from_path("m/MovieScript 1.ls", src)], 0);
    let fileio: Vec<_> = r
        .items
        .iter()
        .filter(|i| i.name.to_ascii_lowercase().replace(' ', "") == "fileio")
        .collect();
    assert_eq!(fileio.len(), 1, "{:?}", r.items);
    assert_eq!(fileio[0].uses, 3);
    // and no status class can grow the list without bound
    let many: String = (0..5000)
        .map(|i| format!("v = xtra(\"{}FileIO\")\n", " ".repeat(i % 60)))
        .collect();
    let flood = format!("on y\n{many}end\n");
    let junk: Vec<String> = (0..5000).map(|i| format!("j{i}")).collect();
    let r = assess(&junk, &[Script::from_path("m/MovieScript 2.ls", &flood)], 0);
    assert!(r.items.len() <= 300, "bounded: {}", r.items.len());
}

#[test]
fn a_spelling_variant_seen_first_cannot_hide_a_known_problem() {
    let assets = vec!["flash Component".to_owned(), "flashComponent".to_owned()];
    let r = assess(&assets, &[], 0);
    assert!(
        r.items.iter().all(|i| i.status == Status::NotSupported),
        "{:?}",
        r.items
    );
    // a flood of unknown names before and after cannot push it out either
    let mut flood: Vec<String> = (0..5000).map(|i| format!("junk{i}")).collect();
    flood.push("flashComponent".into());
    flood.extend((0..5000).map(|i| format!("more{i}")));
    let r = assess(&flood, &[], 0);
    assert!(
        r.items.iter().any(|i| i.status == Status::NotSupported),
        "{}",
        r.summary()
    );
}
