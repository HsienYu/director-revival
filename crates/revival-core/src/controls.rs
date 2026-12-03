//! What a viewer can do with a work: the mouse, keyboard, pointer and timer
//! inputs its Lingo reacts to, and what each does, read from the restored
//! Lingo source. A static reading: it finds event handlers and the keys a
//! script compares against, not every runtime path.

use crate::viewer::json_string;

/// A restored Lingo script.
#[derive(Debug, Clone)]
pub struct Script {
    /// Path relative to the movie's `lingo/` folder.
    pub path: String,
    /// `behavior`, `movie`, `parent`, `score` or `script`.
    pub kind: String,
    /// The script's name, or its type and number when it has none.
    pub name: String,
    pub source: String,
}

impl Script {
    /// A script from ProjectorRays' file name, e.g.
    /// `casts/Internal/BehaviorScript 30 - GoLanguage.ls`.
    pub fn from_path(path: &str, source: &str) -> Self {
        let file = path.rsplit('/').next().unwrap_or(path);
        let stem = file.strip_suffix(".ls").unwrap_or(file);
        let (head, name) = match stem.split_once(" - ") {
            Some((h, n)) => (h, n.to_owned()),
            None => (stem, stem.to_owned()),
        };
        let kind = if head.starts_with("BehaviorScript") {
            "behavior"
        } else if head.starts_with("MovieScript") {
            "movie"
        } else if head.starts_with("ParentScript") {
            "parent"
        } else if head.starts_with("ScoreScript") {
            "score"
        } else {
            "script"
        };
        Script {
            path: path.to_owned(),
            kind: kind.to_owned(),
            name,
            source: source.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Mouse,
    Keyboard,
    /// The script reads the pointer position or button state itself.
    Pointer,
    Timer,
}

impl Device {
    pub fn label(self) -> &'static str {
        match self {
            Device::Mouse => "mouse",
            Device::Keyboard => "keyboard",
            Device::Pointer => "pointer",
            Device::Timer => "timer",
        }
    }
}

/// One input the work reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub device: Device,
    /// The handler (`mouseUp`, `keyDown`, `timeOut`) or what is polled.
    pub event: String,
    /// The script it is in.
    pub script: String,
    /// `behavior` (on sprites that use it) or `movie` (anywhere).
    pub scope: String,
    /// Keys a keyboard handler reacts to, when they can be read.
    pub keys: Vec<String>,
    /// What it does, briefly.
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Controls {
    pub controls: Vec<Control>,
}

const MOUSE: &[&str] = &[
    "mouseUp",
    "mouseDown",
    "mouseUpOutside",
    "mouseEnter",
    "mouseLeave",
    "mouseWithin",
    "rightMouseUp",
    "rightMouseDown",
];
const KEYS: &[&str] = &["keyDown", "keyUp"];

/// Names of common Mac key codes.
fn key_code_name(code: &str) -> String {
    let name = match code {
        "123" => Some("left arrow"),
        "124" => Some("right arrow"),
        "125" => Some("down arrow"),
        "126" => Some("up arrow"),
        "36" => Some("return"),
        "76" => Some("enter"),
        "49" => Some("space"),
        "53" => Some("escape"),
        "51" => Some("delete"),
        "48" => Some("tab"),
        _ => None,
    };
    match name {
        Some(n) => format!("key code {code} ({n})"),
        None => format!("key code {code}"),
    }
}

/// The handlers of a script: (name, body lines).
fn handlers(source: &str) -> Vec<(String, Vec<&str>)> {
    let mut out = Vec::new();
    let mut current: Option<(String, Vec<&str>)> = None;
    for line in source.lines() {
        let t = line.trim();
        let lower = t.to_ascii_lowercase();
        if !line.starts_with(' ') && lower.starts_with("on ") {
            if let Some(h) = current.take() {
                out.push(h);
            }
            let name = t[3..]
                .split(|c: char| c.is_whitespace() || c == ',')
                .next()
                .unwrap_or("")
                .to_owned();
            current = Some((name, Vec::new()));
        } else if !line.starts_with(' ') && lower == "end" {
            if let Some(h) = current.take() {
                out.push(h);
            }
        } else if let Some((_, body)) = current.as_mut() {
            body.push(t);
        }
    }
    if let Some(h) = current.take() {
        out.push(h);
    }
    out
}

/// The text of every `"..."` literal in `s`.
fn literals(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find('"') {
        let after = &rest[a + 1..];
        let Some(b) = after.find('"') else { break };
        out.push(after[..b].to_owned());
        rest = &after[b + 1..];
    }
    out
}

/// What a line does, if it does something worth naming. A one-line
/// `if ... then <statement>` is judged by its statement.
fn action(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    if lower.starts_with("if ")
        && let Some(i) = lower.find(" then ")
    {
        let rest = line[i + 6..].trim();
        if !rest.is_empty() {
            return statement_action(rest);
        }
    }
    statement_action(line)
}

fn statement_action(line: &str) -> Option<String> {
    let l = line.to_ascii_lowercase();
    let lits = literals(line);
    if l.starts_with("go(")
        || l.starts_with("go to")
        || l.starts_with("go ")
        || l.starts_with("play movie")
    {
        if l.contains("movie") || (l.starts_with("go(") && line.contains(',')) {
            return Some(match lits.last() {
                Some(m) => format!("go to movie \"{m}\""),
                None => "go to another movie".into(),
            });
        }
        return Some(match lits.first() {
            Some(m) => format!("go to marker \"{m}\""),
            None if l.contains("next") => "go to the next marker".into(),
            None if l.contains("previous") => "go to the previous marker".into(),
            None => "go to another frame".into(),
        });
    }
    if l.starts_with("quit") || l.starts_with("halt") {
        return Some("quit".into());
    }
    if l.contains("cursor(") || l.contains("the cursor") || l.contains(".cursor") {
        return Some("change the cursor".into());
    }
    if l.contains("puppetsound")
        || (l.contains("sound(") && (l.contains(".play") || l.contains(".queue")))
    {
        return Some("play a sound".into());
    }
    if l.contains("sound(") && l.contains(".stop") {
        return Some("stop a sound".into());
    }
    if l.contains(".movierate") || l.contains(".movietime") {
        return Some("control the video".into());
    }
    if l.contains(".scrollbyline") || l.contains(".scrollbypage") || l.contains(".scrolltop") {
        return Some("scroll text".into());
    }
    if l.contains(".color =")
        || l.contains(".forecolor")
        || l.contains(".bgcolor")
        || l.contains(".ink =")
        || l.contains(".blend =")
        || (l.contains(".member =") && l.starts_with("sprite("))
        || l.starts_with("set the member of sprite")
    {
        return Some("change how an item looks".into());
    }
    if l.starts_with("alert") {
        return Some("show a message".into());
    }
    if l.starts_with("open ") || l.contains("gotonetpage") {
        return Some("open another program or page".into());
    }
    // a global assignment: gName = ...
    if let Some((lhs, _)) = line.split_once('=') {
        let lhs = lhs.trim();
        if lhs.starts_with('g')
            && lhs.len() > 1
            && lhs.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && lhs.chars().nth(1).is_some_and(|c| c.is_ascii_uppercase())
        {
            return Some(format!("sets {lhs}"));
        }
    }
    None
}

/// Keys a keyboard handler body compares against. `names` are cast and
/// member names, for keys built into names (`castLib("inters" & the key)`).
fn keys_of(body: &[&str], names: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut push = |k: String| {
        if !k.is_empty() && !keys.contains(&k) {
            keys.push(k);
        }
    };
    let mut in_case = false;
    for line in body {
        let l = line.to_ascii_lowercase();
        if let Some(i) = l.find("the key =")
            && let Some(k) = literals(&line[i..]).first()
        {
            push(k.clone());
        }
        if let Some(i) = l.find("the keycode =") {
            let digits: String = l[i + 13..]
                .trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if !digits.is_empty() {
                push(key_code_name(&digits));
            }
        }
        if l.starts_with("case the key of") || l.starts_with("case the keycode of") {
            in_case = true;
            continue;
        }
        if l.starts_with("end case") {
            in_case = false;
        }
        if in_case && line.trim_end().ends_with(':') {
            for k in literals(line) {
                push(k);
            }
        }
        // "prefix" & the key  ->  the suffixes of names starting with prefix
        if let Some(i) = l.find("\" & the key") {
            let before = &line[..i];
            if let Some(q) = before.rfind('"') {
                let prefix = before[q + 1..].to_ascii_lowercase();
                for n in names {
                    let nl = n.to_ascii_lowercase();
                    if nl.len() > prefix.len() && nl.starts_with(&prefix) {
                        let rest = &n[prefix.len()..];
                        if rest.chars().count() == 1 {
                            push(rest.to_owned());
                        }
                    }
                }
            }
        }
    }
    keys
}

/// The inputs `scripts` react to. `names` are the movie's cast library and
/// member names (used to read keys built into names).
pub fn analyse(scripts: &[Script], names: &[String]) -> Controls {
    let mut out = Controls::default();
    for s in scripts {
        for (handler, body) in handlers(&s.source) {
            let mut actions: Vec<String> = Vec::new();
            for line in &body {
                if let Some(a) = action(line)
                    && !actions.contains(&a)
                    && actions.len() < 8
                {
                    actions.push(a);
                }
            }
            let device = if MOUSE.iter().any(|m| m.eq_ignore_ascii_case(&handler)) {
                Some(Device::Mouse)
            } else if KEYS.iter().any(|k| k.eq_ignore_ascii_case(&handler)) {
                Some(Device::Keyboard)
            } else if handler.eq_ignore_ascii_case("timeOut") {
                Some(Device::Timer)
            } else {
                None
            };
            let mut push =
                |device: Device, event: String, keys: Vec<String>, actions: Vec<String>| {
                    out.controls.push(Control {
                        device,
                        event,
                        script: s.name.clone(),
                        scope: s.kind.clone(),
                        keys,
                        actions,
                    });
                };
            match device {
                Some(Device::Keyboard) => {
                    let keys = keys_of(&body, names);
                    push(Device::Keyboard, handler.clone(), keys, actions.clone());
                }
                Some(d) => push(d, handler.clone(), Vec::new(), actions.clone()),
                None => {
                    // inputs a handler polls itself
                    let text = body.join("\n").to_ascii_lowercase();
                    if [
                        "the mouseloc",
                        "the mouseh",
                        "the mousev",
                        "rollover",
                        "the stilldown",
                        "the mousedown",
                        "the clickon",
                    ]
                    .iter()
                    .any(|p| text.contains(p))
                    {
                        push(
                            Device::Pointer,
                            format!("{handler} (reads the pointer)"),
                            Vec::new(),
                            actions.clone(),
                        );
                    }
                    if text.contains("keypressed") || text.contains("the key ") {
                        push(
                            Device::Keyboard,
                            format!("{handler} (reads the keyboard)"),
                            keys_of(&body, names),
                            actions.clone(),
                        );
                    }
                }
            }
        }
    }
    out
}

/// How an input reads in a sentence.
fn verb(c: &Control) -> String {
    match c.device {
        Device::Mouse => match c.event.to_ascii_lowercase().as_str() {
            "mousedown" => "Press".into(),
            "mouseenter" => "Pointer over".into(),
            "mouseleave" => "Pointer leaves".into(),
            "mousewithin" => "Pointer moving over".into(),
            "rightmouseup" | "rightmousedown" => "Right-click".into(),
            "mouseupoutside" => "Release outside".into(),
            _ => "Click".into(),
        },
        Device::Keyboard if !c.keys.is_empty() => {
            format!(
                "{} {}",
                if c.keys.len() == 1 { "Key" } else { "Keys" },
                c.keys.join(", ")
            )
        }
        Device::Keyboard => "Any key".into(),
        Device::Pointer => "Follows the pointer".into(),
        Device::Timer => "After a time without input".into(),
    }
}

impl Controls {
    /// The controls as plain sentences, inputs with the same effect merged:
    /// "Click (2 items): go to movie "Titre", then to marker D or E".
    pub fn lines(&self) -> Vec<String> {
        // group by the verb and the actions with marker names taken out
        let mut groups: Vec<(String, Vec<String>, Vec<String>, usize)> = Vec::new();
        for c in &self.controls {
            let v = verb(c);
            let mut markers = Vec::new();
            let general: Vec<String> = c
                .actions
                .iter()
                .map(|a| match a.strip_prefix("go to marker ") {
                    Some(m) => {
                        markers.push(m.trim_matches('"').to_owned());
                        "go to a marker".to_owned()
                    }
                    None => a.clone(),
                })
                .collect();
            match groups.iter_mut().find(|g| g.0 == v && g.1 == general) {
                Some(g) => {
                    g.3 += 1;
                    for m in markers {
                        if !g.2.contains(&m) {
                            g.2.push(m);
                        }
                    }
                }
                None => groups.push((v, general, markers, 1)),
            }
        }
        groups
            .into_iter()
            .map(|(v, actions, markers, n)| {
                let what: Vec<String> = actions
                    .iter()
                    .map(|a| {
                        if a == "go to a marker" && !markers.is_empty() {
                            format!("go to marker {}", markers.join(" or "))
                        } else {
                            a.clone()
                        }
                    })
                    .collect();
                let what = if what.is_empty() {
                    "reacts (no effect named)".to_owned()
                } else {
                    what.join(", ")
                };
                let who = if n > 1 {
                    format!(" ({n} items)")
                } else {
                    String::new()
                };
                crate::text::for_terminal(&format!("{v}{who}: {what}"), 300)
            })
            .collect()
    }

    /// One short line, e.g. "4 click actions; keys D, E, F, I, S".
    pub fn summary(&self) -> String {
        let count = |d: Device| self.controls.iter().filter(|c| c.device == d).count();
        let mut parts = Vec::new();
        let clicks = count(Device::Mouse);
        if clicks > 0 {
            parts.push(format!(
                "{clicks} click/hover action{}",
                if clicks == 1 { "" } else { "s" }
            ));
        }
        let mut keys: Vec<String> = self
            .controls
            .iter()
            .filter(|c| c.device == Device::Keyboard)
            .flat_map(|c| c.keys.iter().cloned())
            .collect();
        keys.sort();
        keys.dedup();
        if !keys.is_empty() {
            let shown: Vec<String> = keys.iter().take(12).cloned().collect();
            parts.push(format!("keys {}", shown.join(", ")));
        } else if count(Device::Keyboard) > 0 {
            parts.push("reacts to the keyboard".into());
        }
        if count(Device::Pointer) > 0 {
            parts.push("follows the pointer".into());
        }
        if count(Device::Timer) > 0 {
            parts.push("acts after a time without input".into());
        }
        if parts.is_empty() {
            "no mouse or keyboard handling found".into()
        } else {
            crate::text::for_terminal(&parts.join("; "), 300)
        }
    }

    pub fn to_json(&self) -> String {
        let list = |v: &[String]| {
            v.iter()
                .map(|s| json_string(s))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let items: Vec<String> = self
            .controls
            .iter()
            .map(|c| {
                format!(
                    "    {{ \"device\": {}, \"event\": {}, \"script\": {}, \"scope\": {}, \"keys\": [{}], \"actions\": [{}] }}",
                    json_string(c.device.label()),
                    json_string(&c.event),
                    json_string(&c.script),
                    json_string(&c.scope),
                    list(&c.keys),
                    list(&c.actions)
                )
            })
            .collect();
        let lines: Vec<String> = self.lines().iter().map(|l| json_string(l)).collect();
        format!(
            "{{\n  \"summary\": {},\n  \"lines\": [{}],\n  \"controls\": [\n{}\n  ]\n}}\n",
            json_string(&self.summary()),
            lines.join(", "),
            items.join(",\n")
        )
    }
}

/// The restored scripts under `lingo_dir` (`.ls` files), at most 2,000 and
/// 2 MB each.
pub fn read_scripts(lingo_dir: &std::path::Path) -> Vec<Script> {
    fn walk(dir: &std::path::Path, rel: &str, out: &mut Vec<Script>) {
        let Ok(list) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = list.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if out.len() >= 2000 {
                return;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            if meta.is_dir() {
                walk(&e.path(), &child, out);
            } else if meta.is_file()
                && name.ends_with(".ls")
                && meta.len() <= 2 * 1024 * 1024
                && let Ok(text) = std::fs::read_to_string(e.path())
            {
                out.push(Script::from_path(&child, &text));
            }
        }
    }
    let mut out = Vec::new();
    walk(lingo_dir, "", &mut out);
    out
}
