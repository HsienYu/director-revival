//! Will a work run in Director Revival's player? A static check of the
//! Xtras a movie uses (asset Xtras in its cast, scripting Xtras its Lingo
//! creates) and of linked media that could not be found, each with a
//! support status for dirplayer with our patches. A guide, not a promise:
//! a supported Xtra can still use a call the player lacks.

use crate::controls::Script;
use crate::viewer::json_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Supported,
    Partial,
    NotSupported,
    Unknown,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Supported => "supported",
            Status::Partial => "partly supported",
            Status::NotSupported => "not supported",
            Status::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    /// "asset Xtra", "scripting Xtra" or "linked media".
    pub kind: String,
    pub uses: usize,
    pub status: Status,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub items: Vec<Item>,
    /// Unknown Xtra names past the listing cap, counted, not listed (kept
    /// apart from `items` so a movie cannot dress one up as an entry).
    pub dropped: usize,
}

/// The Xtra name at the start of an Xtra member's specific data (a
/// big-endian length, then the name), if it is a plausible name.
pub fn xtra_name(specific: &[u8]) -> Option<String> {
    let len = u32::from_be_bytes(specific.get(0..4)?.try_into().ok()?) as usize;
    if len == 0 || len > 64 {
        return None;
    }
    let end = 4usize.checked_add(len)?;
    let raw = specific.get(4..end)?;
    raw.iter()
        .all(|b| b.is_ascii_graphic() || *b == b' ')
        .then(|| String::from_utf8_lossy(raw).into_owned())
}

/// What the player does with an asset Xtra's members.
/// The one form used to classify an Xtra name and to merge its uses:
/// ASCII lower case without spaces. Every name with the same key gets the
/// same status, so a variant seen first cannot hide a known problem, and
/// known keys are finite, so only unknown names need a cap.
fn norm(name: &str) -> String {
    name.to_ascii_lowercase().replace(' ', "")
}

fn asset_status(name: &str) -> (Status, &'static str) {
    match norm(name).as_str() {
        "quicktimemedia" | "quicktime" | "qtvr" => (
            Status::Supported,
            "drawn from the converted MP4 (patch 0002); QuickTime VR is not",
        ),
        "text" | "textxtra" => (Status::Supported, "text members"),
        "font" | "fontxtra" => (Status::Supported, "embedded fonts"),
        "vectorshape" => (Status::Supported, "vector shapes"),
        "flash" | "flashasset" | "flashcomponent" | "swf" => (
            Status::NotSupported,
            "Flash content is turned off in this player (it would need Ruffle from outside)",
        ),
        "shockwave3d" | "3d" | "w3d" => (Status::Partial, "Shockwave 3D is partly implemented"),
        "havok" | "havokphysics" | "physx" | "dynamiks" => {
            (Status::Partial, "physics is partly implemented")
        }
        "swa" | "shockwaveaudio" | "mp3" => {
            (Status::Partial, "compressed sound is partly implemented")
        }
        "windowsmedia" | "mpeg" | "realmedia" | "dvd" | "mpegadvance" => {
            (Status::NotSupported, "no player for this video format")
        }
        _ => (Status::Unknown, "an Xtra this check does not know"),
    }
}

/// What the player does with a scripting Xtra.
fn script_status(name: &str) -> (Status, &'static str) {
    match norm(name).as_str() {
        "fileio" => (
            Status::Partial,
            "reading files works; the browser cannot write to the disk",
        ),
        "xmlparser" => (Status::Supported, "XML parsing"),
        "multiuser" => (Status::Partial, "network play is partly implemented"),
        "curl" | "netlingo" => (Status::Partial, "network calls go through the browser"),
        "openurl" | "sysmenu" | "budapi" | "buddyapi" => (
            Status::Partial,
            "accepted; most system calls do nothing in a browser",
        ),
        _ => (Status::Unknown, "an Xtra this check does not know"),
    }
}

/// Scripting Xtras created in `source`: `xtra("Name")`, `xtra "Name"`.
fn scripting_xtras(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = source.to_ascii_lowercase();
    let mut at = 0;
    while let Some(i) = lower[at..].find("xtra") {
        let start = at + i;
        at = start + 4;
        // a whole word "xtra", followed by ( or space and a string
        if start > 0 && lower.as_bytes()[start - 1].is_ascii_alphanumeric() {
            continue;
        }
        let rest = &source[start + 4..];
        let rest = rest.trim_start_matches(['(', ' ']);
        if let Some(r) = rest.strip_prefix('"')
            && let Some(end) = r.find('"')
        {
            let name = &r[..end];
            if !name.is_empty() && name.len() <= 64 {
                out.push(name.to_owned());
            }
        }
    }
    out
}

/// Assess a movie: the asset Xtra names of its members (one per member),
/// its restored scripts and the number of linked files not found.
pub fn assess(asset_xtras: &[String], scripts: &[Script], missing_links: usize) -> Report {
    // a movie is untrusted: items are indexed by (kind, lower-case name);
    // names with a known status are always listed (there are few of them),
    // unknown ones at most MAX_UNKNOWN, the rest only counted
    const MAX_UNKNOWN: usize = 200;
    let mut items: Vec<Item> = Vec::new();
    let mut index: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut unknown = 0usize;
    let mut dropped = 0usize;
    let mut add = |name: &str, kind: &str, status: Status, note: &str| {
        let key = (kind.to_owned(), norm(name));
        if let Some(&i) = index.get(&key) {
            items[i].uses += 1;
            return;
        }
        if status == Status::Unknown {
            if unknown >= MAX_UNKNOWN {
                dropped += 1;
                return;
            }
            unknown += 1;
        }
        index.insert(key, items.len());
        items.push(Item {
            name: name.to_owned(),
            kind: kind.to_owned(),
            uses: 1,
            status,
            note: note.to_owned(),
        });
    };
    for x in asset_xtras {
        let (s, n) = asset_status(x);
        add(x, "asset Xtra", s, n);
    }
    for s in scripts {
        for x in scripting_xtras(&s.source) {
            let (st, n) = script_status(&x);
            add(&x, "scripting Xtra", st, n);
        }
    }
    if missing_links > 0 {
        items.push(Item {
            name: "linked files".into(),
            kind: "linked media".into(),
            uses: missing_links,
            status: Status::NotSupported,
            note: format!(
                "{missing_links} linked file(s) were not found next to the movie; see manifest.csv"
            ),
        });
    }
    Report { items, dropped }
}

impl Report {
    pub fn summary(&self) -> String {
        let count = |s: Status| self.items.iter().filter(|i| i.status == s).count();
        let (no, part, unknown) = (
            count(Status::NotSupported),
            count(Status::Partial),
            count(Status::Unknown),
        );
        if no + part + unknown == 0 && self.dropped == 0 {
            return "Everything this movie uses is supported".into();
        }
        // a few names per status, then a count, so the summary stays short
        let names = |s: Status| {
            let all: Vec<&str> = self
                .items
                .iter()
                .filter(|i| i.status == s)
                .map(|i| i.name.as_str())
                .collect();
            let mut text = all.iter().take(6).copied().collect::<Vec<_>>().join(", ");
            if all.len() > 6 {
                text.push_str(&format!(" and {} more", all.len() - 6));
            }
            text
        };
        let mut parts = Vec::new();
        if no > 0 {
            parts.push(format!("not supported: {}", names(Status::NotSupported)));
        }
        if part > 0 {
            parts.push(format!("partly supported: {}", names(Status::Partial)));
        }
        if unknown > 0 {
            parts.push(format!("unknown: {}", names(Status::Unknown)));
        }
        if self.dropped > 0 {
            parts.push(format!(
                "{} more unknown Xtra uses not listed",
                self.dropped
            ));
        }
        crate::text::for_terminal(&parts.join("; "), 300)
    }

    pub fn to_json(&self) -> String {
        let items: Vec<String> = self
            .items
            .iter()
            .map(|i| {
                format!(
                    "    {{ \"name\": {}, \"kind\": {}, \"uses\": {}, \"status\": {}, \"note\": {} }}",
                    json_string(&i.name),
                    json_string(&i.kind),
                    i.uses,
                    json_string(i.status.label()),
                    json_string(&i.note)
                )
            })
            .collect();
        format!(
            "{{\n  \"summary\": {},\n  \"dropped\": {},\n  \"items\": [\n{}\n  ]\n}}\n",
            json_string(&self.summary()),
            self.dropped,
            items.join(",\n")
        )
    }
}
