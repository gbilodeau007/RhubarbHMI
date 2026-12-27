//! Python scripts, and the tags and screens they name.

use serde::{Deserialize, Serialize};

/// A Python script. It runs when an action starts it, and by itself as set here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Script {
    pub name: String,
    pub code: String,
    /// Once, when the runtime starts.
    pub on_start: bool,
    /// Again and again, with this time between.
    pub every_ms: Option<u32>,
    /// When one of these tags changes.
    pub on_change: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refers {
    Tag,
    Screen,
}

/// A name written out in a script: `tags["Name"]`, `tags.get("Name")` or
/// `show_screen("Name")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub what: Refers,
    pub name: String,
    pub line: usize,
    /// `tags["Name"] = ...`, also `+=`
    pub writes: bool,
    /// Where the name is in the code.
    at: usize,
}

/// The names written out in a script. Names it puts together while running are not found.
pub fn references(code: &str) -> Vec<Reference> {
    let mut out = Vec::new();
    let mut start = 0;
    for (n, line) in code.split_inclusive('\n').enumerate() {
        if !line.trim_start().starts_with('#') {
            for (call, what) in [("tags[", Refers::Tag), ("tags.get(", Refers::Tag), ("show_screen(", Refers::Screen)] {
                for (i, _) in line.match_indices(call) {
                    // Not my_tags["Name"]
                    if line[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let rest = &line[i + call.len()..];
                    let quoted = rest.trim_start();
                    let Some(q) = quoted.chars().next().filter(|c| "'\"".contains(*c)) else { continue };
                    let Some(name) = quoted[1..].split(q).next().filter(|n| n.len() + 1 < quoted.len() && !n.contains('\\')) else {
                        continue;
                    };
                    let at = start + i + call.len() + (rest.len() - quoted.len()) + 1;
                    let after = quoted[name.len() + 2..].trim_start().strip_prefix(']').unwrap_or_default().trim_start();
                    let ops = ["<<", ">>", "**", "//", "+", "-", "*", "/", "%", "&", "|", "^", "@"];
                    let after = ops.iter().find_map(|o| after.strip_prefix(o)).unwrap_or(after);
                    let writes = what == Refers::Tag && call.ends_with('[') && after.starts_with('=') && !after.starts_with("==");
                    out.push(Reference { what, name: name.into(), line: n + 1, writes, at });
                }
            }
        }
        start += line.len();
    }
    out.sort_by_key(|r| r.at);
    out
}

pub(crate) fn rename_in(code: &str, what: Refers, from: &str, to: &str) -> String {
    let mut out = code.to_string();
    // From the end, so that the places before stay right.
    for r in references(code).iter().rev().filter(|r| r.what == what && r.name == from) {
        let to = to.replace('\\', "\\\\").replace('"', "\\\"").replace('\'', "\\'");
        out.replace_range(r.at..r.at + r.name.len(), &to);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_code() {
        let code = "# tags['no']\nx = tags[ 'A' ] + my_tags['no'] + tags.get(\"é B\", 1)\ntags['C'] += 1; tags[\"A\"]=2\nif tags['D'] == 1 or tags['D'] >= 2: show_screen('S')\ntags[name] = 1\ntags['open\n";
        let r = references(code);
        let short: Vec<_> = r.iter().map(|r| (r.name.as_str(), r.line, r.writes)).collect();
        assert_eq!(
            short,
            [("A", 2, false), ("é B", 2, false), ("C", 3, true), ("A", 3, true), ("D", 4, false), ("D", 4, false), ("S", 4, false)]
        );
        let new = rename_in(code, Refers::Tag, "é B", "Longer name");
        assert!(new.contains("tags.get(\"Longer name\", 1)\ntags['C']"));
        assert_eq!(rename_in(code, Refers::Screen, "A", "x"), code);
    }
}
