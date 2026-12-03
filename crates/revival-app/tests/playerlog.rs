#![allow(clippy::unwrap_used)] // panicking on bad test setup is intended

//! The player window's error log: append-only, capped, sanitized.

use revival_app::playerlog::{MAX_LINE, MAX_LINES, append};

fn tmp(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("revival-plog-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn lines_are_appended_with_a_timestamp() {
    let dir = tmp("a");
    let log = dir.join("player.log");
    append(&log, &["Script error: Handler not found".into()], 1 << 20).unwrap();
    append(&log, &["second".into()], 1 << 20).unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].ends_with("Script error: Handler not found"),
        "{}",
        lines[0]
    );
    assert!(
        lines[0].split(' ').next().unwrap().parse::<u64>().is_ok(),
        "starts with unix seconds"
    );
    assert!(lines[1].ends_with("second"));
}

#[test]
fn hostile_lines_are_bounded_and_cannot_forge_entries() {
    // the player runs third-party code and the movie's Lingo: treat its text as hostile
    let dir = tmp("b");
    let log = dir.join("player.log");
    let long = "x".repeat(MAX_LINE * 3);
    let many: Vec<String> = (0..MAX_LINES * 4).map(|i| format!("line {i}")).collect();
    append(
        &log,
        &[
            long,
            "forged\n123 fake entry\r\u{1b}[31mred\u{202e}rtl".into(),
        ],
        1 << 20,
    )
    .unwrap();
    append(&log, &many, 1 << 20).unwrap();
    let text = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(
        lines.len(),
        2 + MAX_LINES,
        "one physical line per entry, at most MAX_LINES per call"
    );
    assert!(
        lines[0].len() <= MAX_LINE + 40,
        "long line cut: {}",
        lines[0].len()
    );
    assert!(!lines[1].contains('\u{1b}') && !lines[1].contains('\u{202e}'));
    assert!(lines[1].contains("forged") && lines[1].contains("fake entry"));
}

#[test]
fn the_log_is_rotated_when_it_grows_past_the_cap() {
    let dir = tmp("c");
    let log = dir.join("player.log");
    for _ in 0..50 {
        append(&log, &["y".repeat(200)], 4096).unwrap();
    }
    assert!(std::fs::metadata(&log).unwrap().len() <= 4096 + MAX_LINE as u64 + 40);
    assert!(
        dir.join("player.log.1").exists(),
        "the previous log is kept once"
    );
    let files = std::fs::read_dir(&dir).unwrap().count();
    assert_eq!(files, 2, "never more than the log and one old copy");
}

#[test]
fn a_symlinked_log_is_not_followed() {
    let dir = tmp("d");
    let target = dir.join("elsewhere.txt");
    std::fs::write(&target, b"keep").unwrap();
    std::os::unix::fs::symlink(&target, dir.join("player.log")).unwrap();
    assert!(append(&dir.join("player.log"), &["x".into()], 1 << 20).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
}

#[test]
fn a_session_budget_stops_a_flood_from_rotating_earlier_entries_away() {
    use revival_app::playerlog::Budget;
    let dir = tmp("e");
    let log = dir.join("player.log");
    let budget = Budget::new(1000);
    append_within(&budget, &log, &["first error".into()]);
    for _ in 0..100 {
        append_within(&budget, &log, &["z".repeat(500)]);
    }
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("first error"), "the earliest entry survives");
    assert!(text.contains("budget"), "the cut-off is noted once");
    assert!(
        !dir.join("player.log.1").exists(),
        "a flood cannot force a rotation"
    );
    assert!(text.len() < 2000);
}

fn append_within(budget: &revival_app::playerlog::Budget, log: &std::path::Path, lines: &[String]) {
    revival_app::playerlog::append_budgeted(budget, log, lines, 4096).unwrap();
}

#[test]
fn oversized_requests_are_cut_not_refused() {
    // a batch of 50 lines plus a "dropped" note must not lose the whole batch
    use revival_app::playerlog::Budget;
    let dir = tmp("f");
    let log = dir.join("player.log");
    let budget = Budget::new(1 << 20);
    let mut lines: Vec<String> = (0..MAX_LINES).map(|i| format!("l{i}")).collect();
    lines.push("(3 more lines dropped)".into());
    lines.push("\u{4e2d}".repeat(MAX_LINE * 3)); // multibyte, 3 bytes per char
    append_within(&budget, &log, &lines);
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        text.lines().count(),
        MAX_LINES,
        "kept up to MAX_LINES, the rest dropped"
    );
    assert!(text.contains("l0") && text.contains(&format!("l{}", MAX_LINES - 1)));
}

#[test]
fn the_budget_counts_the_bytes_written() {
    use revival_app::playerlog::Budget;
    let dir = tmp("g");
    let log = dir.join("player.log");
    let budget = Budget::new(3000);
    for _ in 0..20 {
        append_within(&budget, &log, &["\u{4e2d}".repeat(MAX_LINE)]);
    }
    let len = std::fs::metadata(&log).unwrap().len();
    assert!(
        len <= 3000 + 200,
        "wrote {len} bytes for a 3000-byte budget"
    );
}

#[test]
fn a_new_playback_gets_a_fresh_budget() {
    use revival_app::playerlog::Budget;
    let dir = tmp("h");
    let log = dir.join("player.log");
    let budget = Budget::new(100);
    append_within(&budget, &log, &["x".repeat(500)]);
    append_within(&budget, &log, &["after exhaustion".into()]);
    assert!(
        !std::fs::read_to_string(&log)
            .unwrap()
            .contains("after exhaustion")
    );
    budget.reset();
    append_within(&budget, &log, &["next movie".into()]);
    assert!(
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("next movie")
    );
}
