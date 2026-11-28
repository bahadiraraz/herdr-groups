//! The managed block in Herdr's config.toml: the agent row layout that makes
//! headers their own entries. Only the text between the markers is ever
//! touched; theme, tab bar and every other setting stay as they are.

use crate::settings::Settings;
use std::path::{Path, PathBuf};
use std::process::Command;
use toml_edit::DocumentMut;

pub const START: &str = "# >>> herdr-groups (managed block, do not edit) >>>";
pub const END: &str = "# <<< herdr-groups <<<";
/// Header colour that matches the Dracula theme's sidebar text.
const DRACULA_HEADER: &str = "#d2d2dc";

pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("HERDR_CONFIG_PATH").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/herdr/config.toml")
}

/// The block for a given theme name and settings.
pub fn block(theme: Option<&str>, cfg: &Settings, spaces: bool) -> String {
    let color = match cfg.header_color.as_str() {
        "auto" if theme == Some("dracula") => Some(DRACULA_HEADER),
        "auto" | "none" | "" => None,
        c if is_hex(c) => Some(c),
        _ => None,
    };
    let mut style = format!("bold = {}", cfg.header_bold);
    if let Some(c) = color {
        style.push_str(&format!(", fg = \"{c}\""));
    }
    let mut lines: Vec<String> = [
        START,
        "# Agent rows are one line each, so every dot and name sits in the same",
        "# column. Group headers and the blank line between groups are separate",
        "# entries: herdr-groups reports them as `hermes` panes that draw only $grp.",
        "[ui.sidebar.agents]",
        "rows = [[\"state_icon\", \"agent\", { token = \"$tabk\", dim = true }]]",
        "",
        "[ui.sidebar.agents.rows_by_agent]",
        &format!(
            "{} = [[{{ token = \"$grp\", {style} }}]]",
            crate::groups::HEADER_AGENT
        ),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if spaces {
        lines.extend([
            String::new(),
            "# Spaces list: agent summary per workspace ($gsum); the header".into(),
            "# workspace's name is hidden (its state icon cannot be).".into(),
            "[ui.sidebar.spaces]".into(),
            format!(
                "rows = [[\"state_icon\", {{ token = \"workspace\", rules = [{{ equals = \"{}\", hide = true }}] }}, {{ token = \"$gsum\", dim = true }}], [\"branch\", \"git_status\"]]",
                crate::groups::HEADER_LABEL
            ),
        ]);
    }
    lines.push(END.into());
    lines.join("\n")
}

fn is_hex(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

/// The text with our block (and the blank lines before it) removed.
pub fn strip_block(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(s) = out.find(START) {
        let Some(e) = out[s..].find(END).map(|i| s + i + END.len()) else {
            break;
        };
        let e = if out[e..].starts_with('\n') { e + 1 } else { e };
        let s = out[..s].trim_end_matches('\n').len();
        out.replace_range(s..e, "\n");
    }
    out
}

fn theme_name(doc: &DocumentMut) -> Option<String> {
    doc.get("theme")?.get("name")?.as_str().map(str::to_string)
}

fn has_table(doc: &DocumentMut, name: &str) -> bool {
    doc.get("ui")
        .and_then(|u| u.get("sidebar"))
        .and_then(|s| s.get(name))
        .is_some()
}

/// The new config text, or why we refuse to write one.
pub fn with_block(text: &str, cfg: &Settings) -> Result<String, String> {
    let outside = strip_block(text);
    let doc: DocumentMut = outside
        .parse()
        .map_err(|e| format!("config.toml does not parse, not touching it: {e}"))?;
    if has_table(&doc, "agents") {
        return Err(
            "config.toml already has its own [ui.sidebar.agents] (maybe another \
                    plugin's block); not touching it"
                .into(),
        );
    }
    let theme = theme_name(&doc);
    // The spaces part only if the user has no [ui.sidebar.spaces] of their own.
    let spaces = cfg.spaces_summary && !has_table(&doc, "spaces");
    let head = outside.trim_end_matches('\n');
    let sep = if head.trim().is_empty() { "" } else { "\n\n" };
    Ok(format!(
        "{head}{sep}{}\n",
        block(theme.as_deref(), cfg, spaces)
    ))
}

fn timestamp() -> String {
    // Local time without extra crates: localtime_r + strftime.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        let mut buf = [0u8; 32];
        let n = libc::strftime(
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            c"%Y%m%d-%H%M%S".as_ptr(),
            &tm,
        );
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
}

fn backup(path: &Path) -> Result<PathBuf, String> {
    let ts = timestamp();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut b = path.with_file_name(format!("{name}.bak-groups-{}", &ts[..13]));
    if b.exists() {
        b = path.with_file_name(format!("{name}.bak-groups-{ts}"));
    }
    std::fs::copy(path, &b).map_err(|e| format!("backup {}: {e}", b.display()))?;
    Ok(b)
}

/// `herdr config check` for the config at HERDR_CONFIG_PATH (or the default).
fn check() -> Result<String, String> {
    let out = Command::new("herdr")
        .args(["config", "check"])
        .output()
        .map_err(|e| format!("cannot run herdr: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let msg = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr))
        .trim()
        .to_string();
    if out.status.success() && stdout.trim().ends_with("ok") {
        Ok(msg)
    } else {
        Err(msg)
    }
}

fn reload(log: &mut Vec<String>) {
    match crate::herdr::call("server.reload_config", serde_json::json!({})) {
        Ok(r) => {
            let diag = r
                .get("diagnostics")
                .filter(|d| !d.is_null() && d.as_array().is_none_or(|a| !a.is_empty()))
                .map(|d| format!(" {d}"))
                .unwrap_or_default();
            log.push(format!(
                "reload: {}{diag}",
                r["status"].as_str().unwrap_or("ok")
            ));
        }
        Err(e) => log.push(format!("reload failed (restart Herdr to apply): {e}")),
    }
}

/// Write `new` over `old`: optional file backup, then `herdr config check`.
/// If Herdr rejects it the old text goes back and nothing is reloaded.
fn write_checked(
    path: &Path,
    old: &str,
    new: &str,
    keep_backup: bool,
) -> Result<Vec<String>, String> {
    let mut log = vec![];
    if keep_backup && path.exists() {
        log.push(format!("backup: {}", backup(path)?.display()));
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).ok();
    }
    std::fs::write(path, new).map_err(|e| format!("write {}: {e}", path.display()))?;
    match check() {
        Ok(msg) => log.push(format!("config check: {msg}")),
        Err(msg) => {
            std::fs::write(path, old).ok();
            return Err(format!(
                "config check failed, previous config restored: {msg}"
            ));
        }
    }
    reload(&mut log);
    Ok(log)
}

/// Bring the managed block in line with the settings: written (or updated)
/// when grouping is on, removed when it is off. `keep_backup` copies the
/// config aside first (used by setup/uninstall; live edits from the settings
/// screen only touch our own block and restore it in memory on failure).
pub fn apply(cfg: &Settings, keep_backup: bool) -> Result<Vec<String>, String> {
    let path = config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let new = if cfg.enabled {
        with_block(&text, cfg)?
    } else if text.contains(START) {
        format!("{}\n", strip_block(&text).trim_end_matches('\n'))
    } else {
        text.clone()
    };
    if new == text {
        return Ok(vec![format!("config block up to date: {}", path.display())]);
    }
    write_checked(&path, &text, &new, keep_backup)
}

/// Remove the managed block whatever the settings say.
pub fn remove() -> Result<Vec<String>, String> {
    let cfg = Settings {
        enabled: false,
        ..Settings::default()
    };
    apply(&cfg, true)
}

/// Whether the managed block is in the config right now.
pub fn installed() -> bool {
    std::fs::read_to_string(config_path())
        .map(|t| t.contains(START))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str =
        "onboarding = false\n\n[theme]\nname = \"dracula\"\n\n[ui]\nsidebar_width = 22\n";

    #[test]
    fn adds_block_with_theme_colour() {
        let out = with_block(BASE, &Settings::default()).unwrap();
        assert!(out.starts_with(BASE));
        assert!(out.contains("hermes = [[{ token = \"$grp\", bold = true, fg = \"#d2d2dc\" }]]"));
        assert!(out.parse::<DocumentMut>().is_ok());
    }

    #[test]
    fn no_colour_for_other_themes() {
        let out = with_block("[theme]\nname = \"nord\"\n", &Settings::default()).unwrap();
        assert!(out.contains("bold = true }"));
    }

    #[test]
    fn idempotent_and_removable() {
        let once = with_block(BASE, &Settings::default()).unwrap();
        assert_eq!(with_block(&once, &Settings::default()).unwrap(), once);
        let back = format!("{}\n", strip_block(&once).trim_end_matches('\n'));
        assert_eq!(back, BASE);
    }

    #[test]
    fn keeps_text_after_block() {
        let text = format!(
            "{}\n\n[keys]\nx = 1\n",
            with_block(BASE, &Settings::default()).unwrap()
        );
        let stripped = strip_block(&text);
        assert!(!stripped.contains("herdr-groups"));
        assert!(stripped.contains("[keys]\nx = 1"));
        assert!(stripped.contains("sidebar_width = 22"));
    }

    #[test]
    fn style_follows_settings() {
        let cfg = Settings {
            header_bold: false,
            header_color: "#ff79c6".into(),
            ..Settings::default()
        };
        let out = with_block("", &cfg).unwrap();
        assert!(out.contains("{ token = \"$grp\", bold = false, fg = \"#ff79c6\" }"));
        let bad = Settings {
            header_color: "pink".into(),
            ..Settings::default()
        };
        assert!(with_block("", &bad).unwrap().contains("bold = true }"));
    }

    #[test]
    fn spaces_part_only_without_user_table() {
        let out = with_block(BASE, &Settings::default()).unwrap();
        assert!(out.contains("[ui.sidebar.spaces]"));
        assert!(out.contains("equals = \"groups-headers\", hide = true"));
        let mine = format!("{BASE}\n[ui.sidebar.spaces]\nrows = [[\"workspace\"]]\n");
        let out = with_block(&mine, &Settings::default()).unwrap();
        assert_eq!(out.matches("[ui.sidebar.spaces]").count(), 1);
        let off = Settings {
            spaces_summary: false,
            ..Settings::default()
        };
        assert!(!with_block(BASE, &off).unwrap().contains("spaces"));
    }

    #[test]
    fn refuses_foreign_agents_table() {
        let text = format!("{BASE}\n[ui.sidebar.agents]\nrows = []\n");
        assert!(with_block(&text, &Settings::default()).is_err());
        let dotted = format!("{BASE}sidebar.agents.rows = []\n");
        assert!(with_block(&dotted, &Settings::default()).is_err());
    }
}
