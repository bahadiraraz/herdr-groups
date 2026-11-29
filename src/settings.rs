//! herdr-groups settings, stored as TOML in Herdr's per-plugin config dir:
//! `$HERDR_GROUPS_SETTINGS`, else `$HERDR_PLUGIN_CONFIG_DIR/config.toml` (Herdr
//! sets it for plugin processes), else
//! `~/.config/herdr/plugins/config/herdr-groups/config.toml`.
//! Every key is optional. Saving keeps the user's comments (toml_edit).

use std::collections::BTreeMap;
use std::path::PathBuf;
use toml_edit::{value, Array, DocumentMut, Item, Table};

pub const PLUGIN_ID: &str = "herdr-groups";
pub const STATUSES: [&str; 5] = ["working", "blocked", "done", "idle", "unknown"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Tr,
}

impl Lang {
    /// Pick the English or Turkish string.
    pub fn t<'a>(self, en: &'a str, tr: &'a str) -> &'a str {
        match self {
            Lang::En => en,
            Lang::Tr => tr,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub language: Lang,
    /// Group the list at all. Off = Herdr's own flat list, managed block removed.
    pub enabled: bool,
    pub show_total: bool,
    pub show_working: bool,
    pub show_sleeping: bool,
    /// Background agents: show only how many are working ("· 5 working in
    /// background") instead of asleep/awake counts.
    pub background_working_only: bool,
    /// Agent kinds that mean "asleep" (besides agent_status = "sleeping").
    pub sleeping_kinds: Vec<String>,
    pub working_first: bool,
    /// Status order inside a group; statuses left out follow in default order.
    pub status_order: Vec<String>,
    /// Hide workspaces that have no agents at all.
    pub hide_empty_groups: bool,
    pub header_bold: bool,
    /// "auto" (theme colour where known), "none", or "#rrggbb".
    pub header_color: String,
    pub gap_line: bool,
    pub show_tab: bool,
    /// Move the focused agent's group to the top of the list.
    pub follow_focus: bool,
    /// Among agents with the same status, the one that changed last comes first.
    pub follow_messages: bool,
    /// Show only the current workspace's agents (headers hidden).
    pub only_current_group: bool,
    /// Agent summary next to each workspace in the spaces list; also hides
    /// the header workspace's name there.
    pub spaces_summary: bool,
    /// Shell command printing {"label": {"total", "awake", "working"}} for
    /// agents that live outside Herdr; empty = off.
    pub extra_counts_command: String,
    /// Label (prefix) of an existing workspace to hold the header panes,
    /// zoomed away behind its first pane; empty = a workspace of our own.
    pub header_workspace: String,
    /// Workspace label -> icon shown before the header text.
    pub icons: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: Lang::En,
            enabled: true,
            show_total: true,
            show_working: true,
            show_sleeping: true,
            background_working_only: false,
            sleeping_kinds: vec!["letta".into()],
            working_first: true,
            status_order: STATUSES.iter().map(|s| s.to_string()).collect(),
            hide_empty_groups: true,
            header_bold: true,
            header_color: "auto".into(),
            gap_line: true,
            show_tab: true,
            follow_focus: false,
            follow_messages: false,
            only_current_group: false,
            spaces_summary: true,
            extra_counts_command: String::new(),
            header_workspace: String::new(),
            icons: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Rank of a status inside a group (0 first). Sleeping agents use 5.
    pub fn rank(&self, status: &str) -> u8 {
        let mut order: Vec<&str> = self
            .status_order
            .iter()
            .map(String::as_str)
            .filter(|s| STATUSES.contains(s))
            .collect();
        for s in STATUSES {
            if !order.contains(&s) {
                order.push(s);
            }
        }
        order
            .iter()
            .position(|s| *s == status)
            .map(|i| i as u8)
            .unwrap_or(9)
    }

    pub fn is_sleeping(&self, kind: &str, status: &str) -> bool {
        status == "sleeping" || self.sleeping_kinds.iter().any(|k| k == kind)
    }
}

pub fn path() -> PathBuf {
    if let Some(p) = std::env::var_os("HERDR_GROUPS_SETTINGS").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(d) = std::env::var_os("HERDR_PLUGIN_CONFIG_DIR").filter(|p| !p.is_empty()) {
        return PathBuf::from(d).join("config.toml");
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home)
        .join(".config/herdr/plugins/config")
        .join(PLUGIN_ID)
        .join("config.toml")
}

fn list(it: Option<&Item>) -> Option<Vec<String>> {
    if let Some(a) = it?.as_array() {
        return Some(
            a.iter()
                .filter_map(|v| v.as_str())
                .map(String::from)
                .collect(),
        );
    }
    // Also accept "a, b, c".
    it?.as_str().map(split_list)
}

pub fn split_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

pub fn parse(text: &str) -> Settings {
    let doc: DocumentMut = text.parse().unwrap_or_default();
    let d = Settings::default();
    let b = |k: &str, def: bool| doc.get(k).and_then(Item::as_bool).unwrap_or(def);
    let st = |k: &str, def: &str| doc.get(k).and_then(Item::as_str).unwrap_or(def).to_string();
    let icons = doc
        .get("icons")
        .and_then(Item::as_table_like)
        .map(|t| {
            t.iter()
                .filter_map(|(k, v)| Some((k.to_string(), v.as_str()?.to_string())))
                .filter(|(_, v)| !v.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Settings {
        language: if st("language", "en") == "tr" {
            Lang::Tr
        } else {
            Lang::En
        },
        enabled: b("enabled", d.enabled),
        show_total: b("show_total", d.show_total),
        show_working: b("show_working", d.show_working),
        show_sleeping: b("show_sleeping", d.show_sleeping),
        background_working_only: b("background_working_only", d.background_working_only),
        sleeping_kinds: list(doc.get("sleeping_agent_kinds")).unwrap_or(d.sleeping_kinds),
        working_first: b("working_first", d.working_first),
        status_order: list(doc.get("status_order")).unwrap_or(d.status_order),
        hide_empty_groups: b("hide_empty_groups", d.hide_empty_groups),
        header_bold: b("header_bold", d.header_bold),
        header_color: st("header_color", &d.header_color),
        gap_line: b("gap_line", d.gap_line),
        show_tab: b("show_tab", d.show_tab),
        follow_focus: b("follow_focus", d.follow_focus),
        follow_messages: b("follow_messages", d.follow_messages),
        only_current_group: b("only_current_group", d.only_current_group),
        spaces_summary: b("spaces_summary", d.spaces_summary),
        extra_counts_command: st("extra_counts_command", ""),
        header_workspace: st("header_workspace", ""),
        icons,
    }
}

pub fn load() -> Settings {
    parse(&std::fs::read_to_string(path()).unwrap_or_default())
}

const TEMPLATE: &str = "\
# herdr-groups settings. Every key is optional; delete a line for the default.
# Open the settings screen with: herdr plugin action invoke herdr-groups.settings
language = \"en\"
";

fn arr(v: &[String]) -> Item {
    let mut a = Array::new();
    for s in v {
        a.push(s.as_str());
    }
    value(a)
}

/// Write `s` into the TOML text, keeping comments and unknown keys.
pub fn render(text: &str, s: &Settings) -> String {
    let src = if text.trim().is_empty() {
        TEMPLATE
    } else {
        text
    };
    let mut doc: DocumentMut = src.parse().unwrap_or_else(|_| TEMPLATE.parse().unwrap());
    let mut set = |k: &str, v: Item| match doc.get_mut(k).and_then(Item::as_value_mut) {
        Some(old) => {
            let decor = old.decor().clone();
            *old = v.into_value().unwrap();
            *old.decor_mut() = decor;
        }
        None => doc[k] = v,
    };
    set("language", value(s.language.t("en", "tr")));
    set("enabled", value(s.enabled));
    set("show_total", value(s.show_total));
    set("show_working", value(s.show_working));
    set("show_sleeping", value(s.show_sleeping));
    set("background_working_only", value(s.background_working_only));
    set("sleeping_agent_kinds", arr(&s.sleeping_kinds));
    set("working_first", value(s.working_first));
    set("status_order", arr(&s.status_order));
    set("hide_empty_groups", value(s.hide_empty_groups));
    set("header_bold", value(s.header_bold));
    set("header_color", value(s.header_color.as_str()));
    set("gap_line", value(s.gap_line));
    set("show_tab", value(s.show_tab));
    set("follow_focus", value(s.follow_focus));
    set("follow_messages", value(s.follow_messages));
    set("only_current_group", value(s.only_current_group));
    set("spaces_summary", value(s.spaces_summary));
    set(
        "extra_counts_command",
        value(s.extra_counts_command.as_str()),
    );
    set("header_workspace", value(s.header_workspace.as_str()));
    let mut icons = Table::new();
    for (k, v) in &s.icons {
        icons[k.as_str()] = value(v.as_str());
    }
    doc["icons"] = Item::Table(icons);
    doc.to_string()
}

pub fn save(s: &Settings) -> std::io::Result<()> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    std::fs::write(&p, render(&old, s))
}

/// Terminal cell width (enough for labels, symbols and common emoji).
pub fn cell_width(s: &str) -> usize {
    let mut w = 0;
    let mut prev_narrow = false;
    for c in s.chars() {
        let u = c as u32;
        if u == 0xFE0F {
            // Emoji presentation selector widens the previous narrow symbol.
            if prev_narrow {
                w += 1;
            }
            prev_narrow = false;
            continue;
        }
        if u == 0x200B
            || u == 0x200D
            || (0xFE00..=0xFE0E).contains(&u)
            || (0x0300..=0x036F).contains(&u)
        {
            continue;
        }
        let wide = is_wide(u);
        w += if wide { 2 } else { 1 };
        prev_narrow = !wide;
    }
    w
}

fn is_wide(c: u32) -> bool {
    matches!(c,
        0x1100..=0x115F | 0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE
        | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3
        | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E
        | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C
        | 0x2B50 | 0x2B55 | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6 | 0x1F000..=0x1F02F | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A
        | 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F7E0..=0x1F7EB | 0x1F900..=0x1F9FF
        | 0x1FA70..=0x1FAFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_from_empty() {
        assert_eq!(parse(""), Settings::default());
    }

    #[test]
    fn round_trip_keeps_comments() {
        let mut s = Settings {
            language: Lang::Tr,
            gap_line: false,
            ..Settings::default()
        };
        s.icons.insert("api".into(), "🚀".into());
        let text = render("# mine\nenabled = true # keep me\n", &s);
        assert!(text.contains("# mine"));
        assert!(text.contains("# keep me"));
        assert_eq!(parse(&text), s);
        let fresh = render("", &s);
        assert!(fresh.starts_with("# herdr-groups settings"));
        assert_eq!(parse(&fresh), s);
    }

    #[test]
    fn lists_accept_strings() {
        let s = parse("sleeping_agent_kinds = \"letta, other\"\nstatus_order = [\"idle\"]\n");
        assert_eq!(s.sleeping_kinds, ["letta", "other"]);
        assert_eq!(s.rank("idle"), 0);
        assert_eq!(s.rank("working"), 1);
        assert_eq!(s.rank("weird"), 9);
    }

    #[test]
    fn widths() {
        assert_eq!(cell_width("ab"), 2);
        assert_eq!(cell_width("🚀"), 2);
        assert_eq!(cell_width("★"), 1);
        assert_eq!(cell_width("❤\u{fe0f}"), 2);
        assert_eq!(cell_width("\u{200b}"), 0);
    }
}
