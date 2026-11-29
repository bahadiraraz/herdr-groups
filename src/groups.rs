//! The grouping itself: which tokens each pane gets and in what order the
//! sidebar lists them. Pure functions, no I/O.
//!
//! Layout notes (why it is built this way):
//!
//! * Herdr indents every row of a list entry after the first one by two
//!   columns. If a group header were an extra row of an agent's entry, that
//!   agent's dot and name would sit two columns to the right of the others.
//!   So each header is its own list entry: a pane in the plugin's own
//!   workspace (`HEADER_LABEL`), reported as a `HEADER_AGENT` agent, which the
//!   managed config block renders as a single `$grp` row. Agent rows are then
//!   always the first (and only) row of their entry and line up.
//! * The blank line between groups is a separate entry too (a header pane
//!   whose `$grp` is a zero-width space). If it were a second row of the
//!   group's last agent, that agent's click target would be taller than the
//!   others.
//! * Clicking a header or gap entry focuses a pane in the header workspace;
//!   the daemon watches `pane.focused` and redirects to the group's workspace
//!   (see `Plan::redirect`).

use crate::settings::{cell_width, Settings};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// Label of the plugin's own workspace that holds the header panes.
pub const HEADER_LABEL: &str = "groups-headers";
/// Agent kind the header panes are reported as. It must be a kind Herdr
/// knows (`rows_by_agent` rejects unknown keys), and one nobody really runs.
pub const HEADER_AGENT: &str = "hermes";
/// Tokens this plugin writes: `$grp` header text, `$tabk` dim tab name,
/// `$gg` group sort key (gap, header, then agents by status rank, sleeping
/// agents last) and `$gk` the full sort key. The view sorts by `$gg`, then
/// optionally by Herdr's `state_change_seq` (latest change first within the
/// same status), then by `$gk`.
pub const OWNED: [&str; 4] = ["grp", "tabk", "gg", "gk"];
const ZWSP: &str = "\u{200b}";

pub type Tokens = BTreeMap<&'static str, Option<String>>;

/// Every owned token set to null (clears them in Herdr).
pub fn empty_tokens() -> Tokens {
    OWNED.iter().map(|k| (*k, None)).collect()
}

#[derive(Debug, Default)]
pub struct Plan {
    /// pane id -> tokens to report.
    pub tokens: BTreeMap<String, Tokens>,
    /// Header panes needed: one header per group plus one gap between groups.
    pub need: usize,
    /// Header/gap pane -> workspace to focus when it gets clicked.
    pub redirect: HashMap<String, String>,
    /// Header text of each group, in display order (for tests and `status`).
    pub headers: Vec<String>,
    /// Workspace id of each group, in display order.
    pub order: Vec<String>,
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}

struct Group<'a> {
    wid: Option<&'a str>,
    members: Vec<(usize, &'a Value)>,
}

/// Agents that live outside Herdr (from `extra_counts_command`), per
/// workspace label.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extra {
    pub total: u64,
    pub awake: u64,
    pub working: u64,
}

pub type Extras = HashMap<String, Extra>;

/// Everything besides Herdr's own state that shapes the list.
pub struct Ctx<'a> {
    pub cfg: &'a Settings,
    /// Group kept on top by follow_focus.
    pub pinned: Option<&'a str>,
    pub extra: &'a Extras,
}

impl<'a> Ctx<'a> {
    pub fn new(cfg: &'a Settings, extra: &'a Extras) -> Self {
        Ctx {
            cfg,
            pinned: None,
            extra,
        }
    }
}

/// Parse `extra_counts_command` output: {"label": {"total", "awake", "working"}}.
pub fn parse_extras(json: &str) -> Extras {
    let Ok(Value::Object(m)) = serde_json::from_str::<Value>(json) else {
        return Extras::new();
    };
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    m.iter()
        .map(|(k, v)| {
            (
                k.clone(),
                Extra {
                    total: n(v, "total"),
                    awake: n(v, "awake"),
                    working: n(v, "working"),
                },
            )
        })
        .filter(|(_, e)| e.total > 0)
        .collect()
}

/// The spaces-list summary per workspace id: "1/3", "3", "1/3 · 2z", "2z".
/// None for workspaces without agents (and the header workspace).
pub fn spaces_summary(
    agents: &[Value],
    workspaces: &[Value],
    header_ws: Option<&str>,
    cfg: &Settings,
) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    for w in workspaces {
        let Some(wid) = s(w, "workspace_id") else {
            continue;
        };
        if Some(wid) == header_ws {
            continue;
        }
        let (mut total, mut busy, mut sleeping) = (0, 0, 0);
        for a in agents.iter().filter(|a| s(a, "workspace_id") == Some(wid)) {
            let st = s(a, "agent_status").unwrap_or("unknown");
            if cfg.is_sleeping(s(a, "agent").unwrap_or(""), st) {
                sleeping += 1;
            } else {
                total += 1;
                busy += usize::from(st == "working");
            }
        }
        let mut parts = vec![];
        if total > 0 {
            parts.push(if busy > 0 {
                format!("{busy}/{total}")
            } else {
                total.to_string()
            });
        }
        if sleeping > 0 {
            parts.push(format!("{sleeping}z"));
        }
        let text = (!parts.is_empty()).then(|| parts.join(" \u{b7} "));
        out.insert(wid.to_string(), text);
    }
    out
}

pub fn compute(
    agents: &[Value],
    workspaces: &[Value],
    tabs: &[Value],
    header_ws: Option<&str>,
    header_panes: &[String],
    ctx: &Ctx,
) -> Plan {
    let cfg = ctx.cfg;
    let pinned = ctx.pinned;
    let ws_label = |wid: Option<&str>| -> Option<&str> {
        let wid = wid?;
        workspaces
            .iter()
            .find(|w| s(w, "workspace_id") == Some(wid))
            .and_then(|w| s(w, "label"))
    };
    // Extra counts are keyed by label. When two workspaces share a label, only
    // one gets them: the first that has agents, else the first in order.
    let mut owner: HashMap<&str, &str> = HashMap::new();
    for pass in 0..2 {
        for w in workspaces {
            let (Some(wid), Some(label)) = (s(w, "workspace_id"), s(w, "label")) else {
                continue;
            };
            let has_agents = agents.iter().any(|a| s(a, "workspace_id") == Some(wid));
            if (pass == 1 || has_agents) && Some(wid) != header_ws {
                owner.entry(label).or_insert(wid);
            }
        }
    }
    let extra_of = |wid: Option<&str>| -> Extra {
        ws_label(wid)
            .filter(|l| owner.get(l).copied() == wid)
            .and_then(|l| ctx.extra.get(l))
            .copied()
            .unwrap_or_default()
    };
    let ws: HashMap<&str, &Value> = workspaces
        .iter()
        .filter_map(|w| Some((s(w, "workspace_id")?, w)))
        .collect();
    let tab_label: HashMap<&str, &str> = tabs
        .iter()
        .filter_map(|t| Some((s(t, "tab_id")?, s(t, "label").unwrap_or(""))))
        .collect();

    // Groups in order of first appearance, so equal keys keep Herdr's order.
    let mut groups: Vec<Group> = vec![];
    for (idx, a) in agents.iter().enumerate() {
        let wid = s(a, "workspace_id");
        if header_ws.is_some() && wid == header_ws {
            continue;
        }
        match groups.iter_mut().find(|g| g.wid == wid) {
            Some(g) => g.members.push((idx, a)),
            None => groups.push(Group {
                wid,
                members: vec![(idx, a)],
            }),
        }
    }
    for w in workspaces {
        let wid = s(w, "workspace_id");
        if wid.is_none() || wid == header_ws || groups.iter().any(|g| g.wid == wid) {
            continue;
        }
        // Workspaces whose agents all live elsewhere still get a group.
        if !cfg.hide_empty_groups || extra_of(wid).total > 0 {
            groups.push(Group {
                wid,
                members: vec![],
            });
        }
    }

    let status = |a: &Value| s(a, "agent_status").unwrap_or("unknown").to_string();
    let asleep = |a: &Value| cfg.is_sleeping(s(a, "agent").unwrap_or(""), &status(a));
    // "done" ranks as "idle": focusing a done agent marks it seen (idle), and
    // ranking on that moved the clicked row from under the mouse.
    let rank = |a: &Value| {
        if asleep(a) {
            return 5;
        }
        let st = status(a);
        cfg.rank(if st == "done" { "idle" } else { &st })
    };
    let order = |g: &Group| -> (u8, u8, u64) {
        let working = g
            .members
            .iter()
            .any(|(_, a)| status(a) == "working" && !asleep(a))
            || extra_of(g.wid).working > 0;
        let num = g
            .wid
            .and_then(|w| ws.get(w))
            .and_then(|w| w.get("number"))
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .unwrap_or(999);
        let pin = u8::from(pinned.is_none() || g.wid != pinned);
        (pin, u8::from(cfg.working_first && !working), num.min(999))
    };
    // The followed group (follow_focus) first, then working groups (if
    // enabled), then by workspace number (stable sort).
    groups.sort_by_key(|g| order(g));

    let label_of = |g: &Group| -> String {
        g.wid
            .and_then(|w| ws.get(w))
            .and_then(|w| s(w, "label"))
            .or(g.wid)
            .unwrap_or("?")
            .to_string()
    };
    // Icons are padded to the widest one, so labels start in the same column
    // whether the icon is a 2-cell emoji, a 1-cell symbol or missing.
    let icon_of = |g: &Group| cfg.icons.get(&label_of(g)).cloned();
    let icon_w = groups
        .iter()
        .filter_map(|g| icon_of(g).map(|i| cell_width(&i)))
        .max()
        .unwrap_or(0);

    let per_group = if cfg.gap_line { 2 } else { 1 };
    let mut plan = Plan {
        need: (per_group * groups.len()).saturating_sub(per_group - 1),
        ..Plan::default()
    };
    let mut used = 0;
    for (gi, g) in groups.iter_mut().enumerate() {
        g.members.sort_by_key(|(idx, a)| (rank(a), *idx));
        let sleeping = g.members.iter().filter(|(_, a)| asleep(a)).count();
        let total = g.members.len() - sleeping;
        let busy = g
            .members
            .iter()
            .filter(|(_, a)| status(a) == "working" && !asleep(a))
            .count();
        let label = label_of(g);
        let extra = extra_of(g.wid);
        let mut parts = vec![];
        if cfg.show_total && !(total == 0 && (sleeping > 0 || extra.total > 0)) {
            parts.push(if cfg.show_working && busy > 0 {
                format!("{busy}/{total}")
            } else {
                total.to_string()
            });
        } else if cfg.show_working && busy > 0 {
            parts.push(format!("{busy} {}", cfg.language.t("working", "çalışıyor")));
        }
        // Asleep: sleeping panes in Herdr plus extra (background) agents that
        // are not running. Extra agents that are running show separately.
        let l = cfg.language;
        let asleep_all = if cfg.background_working_only {
            sleeping
        } else {
            sleeping + extra.total.saturating_sub(extra.awake) as usize
        };
        if cfg.show_sleeping && asleep_all > 0 {
            parts.push(format!("{asleep_all} {}", l.t("asleep", "uyuyor")));
        }
        if cfg.background_working_only {
            if extra.working > 0 {
                parts.push(format!(
                    "{} {}",
                    extra.working,
                    l.t("working in background", "arkada çalışıyor")
                ));
            }
        } else if extra.awake > 0 {
            let mut p = format!("+{} {}", extra.awake, l.t("awake", "açık"));
            if extra.working > 0 {
                p.push_str(&format!(
                    " ({} {})",
                    extra.working,
                    l.t("working", "çalışıyor")
                ));
            }
            parts.push(p);
        }
        // Full text, no truncation here: the real sidebar width lives in the
        // client (it can be dragged) and is not reported to the server, so
        // Herdr cuts it to fit and shows more as the sidebar grows.
        let mut header = label;
        if icon_w > 0 {
            let icon = icon_of(g).unwrap_or_default();
            let pad = icon_w.saturating_sub(cell_width(&icon));
            header = format!("{icon}{} {header}", " ".repeat(pad));
        }
        for p in parts {
            header.push_str(" \u{b7} ");
            header.push_str(&p);
        }
        let (pin, w, num) = order(g);
        let prefix = format!("{pin}{w}{num:03}");

        // From the second group on: a gap entry (if enabled), then the header.
        let mut slots = vec![];
        if gi > 0 && cfg.gap_line {
            slots.push((ZWSP.to_string(), "0"));
        }
        slots.push((header.clone(), "1"));
        for (text, sub) in slots {
            if let Some(hp) = header_panes.get(used) {
                let mut tok = empty_tokens();
                tok.insert("grp", Some(text));
                tok.insert("gg", Some(format!("{prefix}{sub}")));
                tok.insert("gk", Some(format!("{prefix}{sub}")));
                plan.tokens.insert(hp.clone(), tok);
                if let Some(wid) = g.wid {
                    plan.redirect.insert(hp.clone(), wid.to_string());
                }
            }
            used += 1;
        }
        plan.headers.push(header);
        plan.order.push(g.wid.unwrap_or("").to_string());

        for (idx, a) in &g.members {
            let Some(pid) = s(a, "pane_id") else { continue };
            let mut tok = empty_tokens();
            let part = if asleep(a) { 3 } else { 2 };
            tok.insert("gg", Some(format!("{prefix}{part}{}", rank(a))));
            tok.insert("gk", Some(format!("{prefix}{part}{}{idx:04}", rank(a))));
            if cfg.show_tab {
                if let Some(tab) = s(a, "tab_id").and_then(|t| tab_label.get(t)) {
                    if !tab.is_empty() {
                        // Herdr keeps the agent name and shows as much of the tab as fits.
                        tok.insert("tabk", Some(tab.to_string()));
                    }
                }
            }
            plan.tokens.insert(pid.to_string(), tok);
        }
    }
    // Spare header panes (groups went away, not closed yet) go to the end.
    for hp in header_panes.iter().skip(used) {
        let mut tok = empty_tokens();
        tok.insert("gg", Some("9".into()));
        tok.insert("gk", Some("9".into()));
        plan.tokens.insert(hp.clone(), tok);
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn agent(pane: &str, ws: &str, tab: &str, st: &str) -> Value {
        json!({"pane_id": pane, "workspace_id": ws, "tab_id": tab, "agent_status": st, "agent": "claude"})
    }

    fn fixture() -> (Vec<Value>, Vec<Value>, Vec<Value>) {
        let agents = vec![
            agent("w1:p1", "w1", "w1:t1", "idle"),
            agent("w1:p2", "w1", "w1:t1", "done"),
            agent("w2:p1", "w2", "w2:t1", "idle"),
            agent("w2:p2", "w2", "w2:t2", "working"),
            agent("w3:p1", "w3", "w3:t1", "blocked"),
            agent("wh:p1", "wh", "wh:t1", "idle"),
        ];
        let workspaces = vec![
            json!({"workspace_id": "w1", "number": 1, "label": "alpha"}),
            json!({"workspace_id": "w2", "number": 2, "label": "beta"}),
            json!({"workspace_id": "w3", "number": 3, "label": "gamma"}),
            json!({"workspace_id": "wh", "number": 4, "label": HEADER_LABEL}),
        ];
        let tabs = vec![
            json!({"tab_id": "w1:t1", "label": "main"}),
            json!({"tab_id": "w2:t1", "label": "api"}),
            json!({"tab_id": "w2:t2", "label": ""}),
            json!({"tab_id": "w3:t1", "label": "docs"}),
        ];
        (agents, workspaces, tabs)
    }

    fn hp(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("wh:p{i}")).collect()
    }

    fn sorted(plan: &Plan) -> Vec<String> {
        let mut v: Vec<(String, String)> = plan
            .tokens
            .iter()
            .map(|(p, t)| (t["gk"].clone().unwrap(), p.clone()))
            .collect();
        v.sort();
        v.into_iter().map(|(_, p)| p).collect()
    }

    #[test]
    fn header_need_and_text() {
        let (a, w, t) = fixture();
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &[],
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(plan.need, 5);
        assert_eq!(
            plan.headers,
            ["beta \u{b7} 1/2", "alpha \u{b7} 2", "gamma \u{b7} 1"]
        );
        assert!(plan.tokens.keys().all(|p| !p.starts_with("wh:")));
    }

    #[test]
    fn sort_order_working_group_first_then_status() {
        let (a, w, t) = fixture();
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &hp(5),
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(
            sorted(&plan),
            [
                "wh:p1", "w2:p2", "w2:p1", // beta (working) header, working, idle
                // gap, alpha header; done and idle rank alike (clicking a done
                // agent marks it idle; the row must not move), so pane order
                "wh:p2", "wh:p3", "w1:p1", "w1:p2", "wh:p4", "wh:p5",
                "w3:p1", // gap, gamma header
            ]
        );
        assert_eq!(plan.tokens["wh:p2"]["grp"].as_deref(), Some("\u{200b}"));
        assert_eq!(plan.redirect["wh:p1"], "w2");
        assert_eq!(plan.redirect["wh:p2"], "w1");
        assert_eq!(plan.redirect["wh:p5"], "w3");
    }

    #[test]
    fn tab_token_and_empty_tab() {
        let (a, w, t) = fixture();
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &hp(5),
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(plan.tokens["w2:p1"]["tabk"].as_deref(), Some("api"));
        assert_eq!(plan.tokens["w2:p2"]["tabk"], None);
        assert_eq!(plan.tokens["w2:p2"]["grp"], None);
    }

    #[test]
    fn spare_header_panes_go_last() {
        let (a, w, t) = fixture();
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &hp(7),
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(plan.tokens["wh:p7"]["gk"].as_deref(), Some("9"));
        assert_eq!(plan.tokens["wh:p6"]["grp"], None);
        assert_eq!(sorted(&plan).last().map(String::as_str), Some("wh:p7"));
    }

    #[test]
    fn no_working_group_orders_by_number() {
        let (mut a, w, t) = fixture();
        a[3] = agent("w2:p2", "w2", "w2:t2", "idle");
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &[],
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(
            plan.headers,
            ["alpha \u{b7} 2", "beta \u{b7} 2", "gamma \u{b7} 1"]
        );
    }

    #[test]
    fn long_labels_are_not_shortened() {
        let a = vec![agent("w9:p1", "w9", "w9:t1", "idle")];
        let label = "a-very-long-workspace-label-that-will-not-fit";
        let w = vec![json!({"workspace_id": "w9", "number": 9, "label": label})];
        let plan = compute(
            &a,
            &w,
            &[],
            None,
            &[],
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(plan.headers, [format!("{label} \u{b7} 1")]);
        assert_eq!(plan.need, 1);
    }

    #[test]
    fn empty_session() {
        let plan = compute(
            &[],
            &[],
            &[],
            None,
            &hp(1),
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(plan.need, 0);
        assert_eq!(plan.tokens["wh:p1"]["gk"].as_deref(), Some("9"));
    }

    fn with(f: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = Settings::default();
        f(&mut s);
        s
    }

    #[test]
    fn sleeping_agents_counted_apart_and_last() {
        let (mut a, w, t) = fixture();
        a[0]["agent"] = json!("letta");
        a.push(json!({"pane_id": "w1:p9", "workspace_id": "w1", "agent_status": "sleeping"}));
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &hp(5),
            &Ctx::new(&Settings::default(), &Extras::new()),
        );
        assert_eq!(plan.headers[1], "alpha \u{b7} 1 \u{b7} 2 asleep");
        assert_eq!(plan.tokens["w1:p1"]["gg"].as_deref(), Some("1100135"));
        let tr = with(|s| {
            s.language = crate::settings::Lang::Tr;
            s.show_total = false;
        });
        let plan = compute(&a, &w, &t, Some("wh"), &[], &Ctx::new(&tr, &Extras::new()));
        assert_eq!(plan.headers[0], "beta \u{b7} 1 çalışıyor");
        assert_eq!(plan.headers[1], "alpha \u{b7} 2 uyuyor");
    }

    #[test]
    fn counts_can_be_turned_off() {
        let (a, w, t) = fixture();
        let cfg = with(|s| {
            s.show_total = false;
            s.show_working = false;
        });
        let plan = compute(&a, &w, &t, Some("wh"), &[], &Ctx::new(&cfg, &Extras::new()));
        assert_eq!(plan.headers, ["beta", "alpha", "gamma"]);
        let cfg = with(|s| s.show_working = false);
        let plan = compute(&a, &w, &t, Some("wh"), &[], &Ctx::new(&cfg, &Extras::new()));
        assert_eq!(plan.headers[0], "beta \u{b7} 2");
    }

    #[test]
    fn icons_are_padded_to_one_column() {
        let (a, w, t) = fixture();
        let cfg = with(|s| {
            s.icons.insert("beta".into(), "🚀".into());
            s.icons.insert("alpha".into(), "*".into());
        });
        let plan = compute(&a, &w, &t, Some("wh"), &[], &Ctx::new(&cfg, &Extras::new()));
        assert_eq!(
            plan.headers,
            [
                "🚀 beta \u{b7} 1/2",
                "*  alpha \u{b7} 2",
                "   gamma \u{b7} 1"
            ]
        );
    }

    #[test]
    fn no_gap_line_and_no_tabs() {
        let (a, w, t) = fixture();
        let cfg = with(|s| {
            s.gap_line = false;
            s.show_tab = false;
        });
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &hp(3),
            &Ctx::new(&cfg, &Extras::new()),
        );
        assert_eq!(plan.need, 3);
        assert!(plan
            .tokens
            .values()
            .all(|t| t["grp"].as_deref() != Some("\u{200b}")));
        assert!(plan.tokens.values().all(|t| t["tabk"].is_none()));
        assert_eq!(sorted(&plan)[..3], ["wh:p1", "w2:p2", "w2:p1"]);
    }

    #[test]
    fn status_order_working_first_and_empty_groups() {
        let (mut a, mut w, t) = fixture();
        a.remove(4); // gamma has no agents now
        w.push(json!({"workspace_id": "w5", "number": 5, "label": "delta"}));
        let cfg = with(|s| {
            s.working_first = false;
            s.hide_empty_groups = false;
            s.status_order = vec!["idle".into()];
        });
        let plan = compute(
            &a,
            &w,
            &t,
            Some("wh"),
            &hp(7),
            &Ctx::new(&cfg, &Extras::new()),
        );
        assert_eq!(
            plan.headers,
            [
                "alpha \u{b7} 2",
                "beta \u{b7} 1/2",
                "gamma \u{b7} 0",
                "delta \u{b7} 0"
            ]
        );
        let order = sorted(&plan);
        // idle before done in alpha, idle before working in beta
        assert_eq!(order[1..3], ["w1:p1", "w1:p2"]);
        assert_eq!(order[5..7], ["w2:p1", "w2:p2"]);
    }

    #[test]
    fn pinned_group_goes_first() {
        let (a, w, t) = fixture();
        let cfg = Settings::default();
        let extra = Extras::new();
        let ctx = Ctx {
            cfg: &cfg,
            pinned: Some("w3"),
            extra: &extra,
        };
        let plan = compute(&a, &w, &t, Some("wh"), &[], &ctx);
        assert_eq!(plan.order, ["w3", "w2", "w1"]);
        assert_eq!(plan.headers[0], "gamma \u{b7} 1");
    }

    #[test]
    fn extra_counts_go_to_one_workspace_per_label() {
        let cfg = Settings::default();
        let extra = parse_extras(r#"{"alpha": {"total": 5, "awake": 0, "working": 0}}"#);
        let a = vec![agent("w1:p1", "w1", "w1:t1", "idle")];
        let w = vec![
            json!({"workspace_id": "w1", "number": 1, "label": "alpha"}),
            json!({"workspace_id": "w2", "number": 2, "label": "alpha"}),
        ];
        let t = vec![json!({"tab_id": "w1:t1", "label": "main"})];
        let plan = compute(&a, &w, &t, None, &[], &Ctx::new(&cfg, &extra));
        assert_eq!(
            plan.headers
                .iter()
                .filter(|h| h.contains("5 asleep"))
                .count(),
            1
        );
    }

    #[test]
    fn extra_counts_add_groups_and_text() {
        let (a, w, t) = fixture();
        let extra = parse_extras(
            r#"{"docs": {"total": 21, "awake": 3, "working": 0},
                                     "gamma": {"total": 2, "awake": 2, "working": 1},
                                     "nobody": {"total": 0}}"#,
        );
        assert_eq!(extra.len(), 2);
        let cfg = Settings::default();
        let mut w = w;
        w.push(json!({"workspace_id": "w7", "number": 7, "label": "docs"}));
        let plan = compute(&a, &w, &t, Some("wh"), &[], &Ctx::new(&cfg, &extra));
        assert_eq!(
            plan.headers,
            [
                "beta \u{b7} 1/2",
                "gamma \u{b7} 1 \u{b7} +2 awake (1 working)",
                "alpha \u{b7} 2",
                "docs \u{b7} 18 asleep \u{b7} +3 awake",
            ]
        );
    }

    #[test]
    fn background_working_only_text() {
        let (a, w, t) = fixture();
        let extra = parse_extras(
            r#"{"docs": {"total": 21, "awake": 3, "working": 2},
                "gamma": {"total": 2, "awake": 1, "working": 0}}"#,
        );
        let cfg = Settings {
            background_working_only: true,
            ..Settings::default()
        };
        let mut w = w;
        w.push(json!({"workspace_id": "w7", "number": 7, "label": "docs"}));
        let plan = compute(&a, &w, &t, Some("wh"), &[], &Ctx::new(&cfg, &extra));
        assert!(plan
            .headers
            .contains(&"docs \u{b7} 2 working in background".to_string()));
        assert!(plan.headers.contains(&"gamma \u{b7} 1".to_string()));
    }

    #[test]
    fn spaces_summary_text() {
        let (mut a, w, _) = fixture();
        a.push(json!({"pane_id": "w3:p9", "workspace_id": "w3", "agent": "letta", "agent_status": "idle"}));
        let s = spaces_summary(&a, &w, Some("wh"), &Settings::default());
        assert_eq!(s["w1"].as_deref(), Some("2"));
        assert_eq!(s["w2"].as_deref(), Some("1/2"));
        assert_eq!(s["w3"].as_deref(), Some("1 \u{b7} 1z"));
        assert!(!s.contains_key("wh"));
    }
}
