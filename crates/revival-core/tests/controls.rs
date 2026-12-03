#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! What a viewer can do with a work: the mouse, keyboard and other inputs
//! its Lingo reacts to, and what each does.

mod common;

use revival_core::controls::{Device, Script, analyse};

fn script(path: &str, source: &str) -> Script {
    Script::from_path(path, source)
}

#[test]
fn script_kind_and_name_come_from_the_file_name() {
    let s = script(
        "Menu_1/casts/Internal/BehaviorScript 30 - GoLanguage.ls",
        "",
    );
    assert_eq!(s.kind, "behavior");
    assert_eq!(s.name, "GoLanguage");
    let m = script("Papillon_1/casts/Internal/MovieScript 6.ls", "");
    assert_eq!(m.kind, "movie");
    assert_eq!(m.name, "MovieScript 6");
}

#[test]
fn clicks_are_listed_with_what_they_do() {
    let c = analyse(
        &[script(
            "M/casts/Internal/BehaviorScript 40 - GoF.ls",
            "on mouseUp me\n  cursor(200)\n  go(1, \"Titre\")\n  go(\"F\")\nend\n",
        )],
        &[],
    );
    assert_eq!(c.controls.len(), 1);
    let k = &c.controls[0];
    assert_eq!(k.device, Device::Mouse);
    assert_eq!(k.event, "mouseUp");
    assert_eq!(k.script, "GoF");
    assert!(
        k.actions.contains(&"go to movie \"Titre\"".to_owned()),
        "{:?}",
        k.actions
    );
    assert!(
        k.actions.contains(&"go to marker \"F\"".to_owned()),
        "{:?}",
        k.actions
    );
    assert!(
        k.actions.iter().any(|a| a.starts_with("change the cursor")),
        "{:?}",
        k.actions
    );
}

#[test]
fn keys_are_found_in_comparisons_and_cases() {
    let src = "on keyDown\n  if the key = \"q\" then quit\n  if the keyCode = 123 then go(\"left\")\n  case the key of\n    \"a\", \"b\":\n      beep\n  end case\nend\n";
    let c = analyse(&[script("M/casts/Internal/MovieScript 1.ls", src)], &[]);
    let k = &c.controls[0];
    assert_eq!(k.device, Device::Keyboard);
    for key in ["q", "a", "b", "key code 123 (left arrow)"] {
        assert!(k.keys.contains(&key.to_owned()), "{key}: {:?}", k.keys);
    }
    assert!(k.actions.contains(&"quit".to_owned()), "{:?}", k.actions);
}

#[test]
fn keys_built_into_names_are_read_from_the_casts_that_exist() {
    // Le Papillon: castLib("inters" & the key) <> VOID switches the language
    let src = "global gLangue\non keyDown\n  if castLib(\"inters\" & the key) <> VOID then\n    gLangue = the key\n  end if\nend\n";
    let names: Vec<String> = [
        "Internal", "videos", "intersF", "intersE", "IntersD", "IntersI", "IntersS",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let c = analyse(&[script("P/casts/Internal/MovieScript 6.ls", src)], &names);
    let k = &c.controls[0];
    let mut keys = k.keys.clone();
    keys.sort();
    assert_eq!(keys, vec!["D", "E", "F", "I", "S"]);
    assert!(
        k.actions.contains(&"sets gLangue".to_owned()),
        "{:?}",
        k.actions
    );
}

#[test]
fn polling_the_pointer_and_timeouts_count_as_inputs() {
    let c = analyse(
        &[
            script(
                "M/casts/Internal/BehaviorScript 2 - follow.ls",
                "on exitFrame me\n  sprite(5).loc = the mouseLoc\n  if the mouseDown then nothing\nend\n",
            ),
            script(
                "M/casts/Internal/MovieScript 3.ls",
                "on startMovie\n  the timeoutLength = 60 * 60\nend\non timeOut\n  go(1, \"Menu\")\nend\n",
            ),
        ],
        &[],
    );
    let devices: Vec<Device> = c.controls.iter().map(|k| k.device).collect();
    assert!(devices.contains(&Device::Pointer), "{devices:?}");
    assert!(devices.contains(&Device::Timer), "{devices:?}");
}

#[test]
fn scripts_without_inputs_give_nothing_and_odd_text_does_not_panic() {
    let c = analyse(
        &[
            script(
                "M/casts/Internal/MovieScript 9.ls",
                "on startMovie\n  put 1\nend\n",
            ),
            script("M/casts/Internal/BehaviorScript 1.ls", "on mouseUp\n"),
            script(
                "odd",
                "\u{0}\u{202e}on keyDown me\n  if the key = \"\" then\nend",
            ),
        ],
        &[],
    );
    assert!(c.controls.iter().all(|k| k.device != Device::Timer));
    assert!(c.summary().len() < 400);
}

#[test]
fn the_summary_is_one_short_line() {
    let c = analyse(
        &[
            script(
                "M/casts/Internal/BehaviorScript 40 - GoF.ls",
                "on mouseUp me\n  go(1, \"Titre\")\nend\n",
            ),
            script(
                "M/casts/Internal/MovieScript 6.ls",
                "on keyDown\n  if the key = \"f\" then nothing\nend\n",
            ),
        ],
        &[],
    );
    let s = c.summary();
    assert!(s.contains("click") && s.contains("f"), "{s}");
    assert!(!s.contains('\n'));
}

#[test]
fn le_papillon_lists_its_clicks_and_language_keys() {
    use revival_core::decompiler::Decompiler;
    let Some(root) = common::require_sample("Multilingue") else {
        return;
    };
    let Some(bin) = common::projectorrays() else {
        assert!(
            std::env::var("REVIVAL_REQUIRE_SAMPLES").as_deref() != Ok("1"),
            "ProjectorRays missing"
        );
        return;
    };
    let d = Decompiler::new(bin);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let out = std::env::temp_dir().join(format!("revival-controls-{}-{nanos}", std::process::id()));
    let req = revival_core::pipeline::ProjectRequest {
        root: &root,
        title: None,
        out_dir: &out,
        options: Default::default(),
        decompiler: Some(d),
        linking: None,
    };
    let summary = revival_core::pipeline::export_project(&req).unwrap();
    let papillon = summary
        .movies
        .iter()
        .find(|m| m.label == "Papillon")
        .unwrap();
    let c = papillon.controls.as_ref().unwrap();
    let keys: Vec<&String> = c
        .controls
        .iter()
        .filter(|k| k.device == Device::Keyboard)
        .flat_map(|k| &k.keys)
        .collect();
    for k in ["D", "E", "F", "I", "S"] {
        assert!(keys.iter().any(|x| x.as_str() == k), "{k}: {keys:?}");
    }
    let menu = summary.movies.iter().find(|m| m.label == "Menu").unwrap();
    let mc = menu.controls.as_ref().unwrap();
    assert!(
        mc.controls
            .iter()
            .any(|k| k.device == Device::Mouse && k.actions.iter().any(|a| a.contains("Titre"))),
        "{mc:?}"
    );
    assert!(out.join("Papillon/controls.json").is_file());
    eprintln!("Papillon: {}\nMenu: {}", c.summary(), mc.summary());
}
