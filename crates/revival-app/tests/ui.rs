//! The app page talks to Rust commands only and never parses strings as HTML or code.

#[test]
fn the_app_page_never_parses_strings_as_html_or_code() {
    for js in [
        include_str!("../ui/app.js"),
        include_str!("../ui/player.js"),
        include_str!("../ui/player-start.js"),
        include_str!("../ui/player-media.js"),
        include_str!("../site/player-site.js"),
    ] {
        for banned in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "eval(",
            "document.write",
            "new Function",
            "javascript:",
        ] {
            assert!(!js.contains(banned), "page script uses {banned}");
        }
    }
    for html in [
        include_str!("../ui/index.html"),
        include_str!("../ui/player.html"),
        include_str!("../site/play.html"),
    ] {
        assert!(!html.contains("<script>"), "no inline scripts");
    }
}

#[test]
fn the_page_may_not_touch_the_file_system_itself() {
    let caps = include_str!("../capabilities/default.json");
    for banned in ["fs:", "shell:", "opener:", "dialog:"] {
        assert!(!caps.contains(banned), "capability grants {banned}");
    }
    let conf = include_str!("../tauri.conf.json");
    assert!(conf.contains("\"csp\""), "a CSP is set");
}

#[test]
fn the_app_interface_is_english_only() {
    // user decision 2026-12-02: the software is English throughout
    for (name, text) in [
        ("index.html", include_str!("../ui/index.html")),
        ("app.js", include_str!("../ui/app.js")),
        ("player.html", include_str!("../ui/player.html")),
        ("player.js", include_str!("../ui/player.js")),
        ("player-start.js", include_str!("../ui/player-start.js")),
        ("player-media.js", include_str!("../ui/player-media.js")),
        ("play.html (site)", include_str!("../site/play.html")),
        ("player-site.js", include_str!("../site/player-site.js")),
    ] {
        let cjk: Vec<char> = text
            .chars()
            .filter(|c| {
                ('\u{3000}'..='\u{9fff}').contains(c) || ('\u{ff00}'..='\u{ffef}').contains(c)
            })
            .collect();
        assert!(cjk.is_empty(), "{name} contains {cjk:?}");
    }
}

#[test]
fn every_command_checks_which_window_calls_it() {
    // the player window runs third-party code and the movie's Lingo; the IPC
    // bridge is injected into every window, so each command checks the caller:
    // all are main-window only except set_scale_mode (the player's own zoom) and
    // player_log (append-only, capped log), which are player-only
    let src = include_str!("../src/lib.rs");
    let commands = src.matches("#[tauri::command]").count();
    let main_only = src.matches("require_main(&window)?").count()
        + src.matches("require_main(&window).ok()?").count();
    let player_only = src.matches("require_player(&window)?").count();
    assert!(
        commands >= 6,
        "expected the app's commands, found {commands}"
    );
    assert_eq!(
        player_only, 2,
        "two player commands: set_scale_mode, player_log"
    );
    assert_eq!(
        main_only + player_only,
        commands,
        "{commands} commands, {main_only} main + {player_only} player checks"
    );
}

#[test]
fn page_scripts_have_no_raw_line_separators() {
    // a raw U+2028/U+2029 inside a regex literal is a syntax error in browsers
    for (name, js) in [
        ("app.js", include_str!("../ui/app.js")),
        ("player.js", include_str!("../ui/player.js")),
        ("player-start.js", include_str!("../ui/player-start.js")),
        ("player-media.js", include_str!("../ui/player-media.js")),
        ("player-site.js", include_str!("../site/player-site.js")),
    ] {
        assert!(
            !js.contains(['\u{2028}', '\u{2029}']),
            "{name} has a raw line separator"
        );
    }
}
