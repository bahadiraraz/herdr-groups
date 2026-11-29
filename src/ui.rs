//! The settings screen (runs in a Herdr popup pane). Every change is saved
//! right away and applied live: the daemon is woken up, and the managed
//! config block is rewritten when a setting that lives there changes.

use crate::settings::{self, cell_width, Lang, Settings};
use crate::{config, daemon};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq)]
enum Row {
    Section(&'static str, &'static str),
    Field(&'static str),
    Icon(String),
}

/// (key, English label, Turkish label, English help, Turkish help)
const FIELDS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "enabled",
        "Grouping",
        "Gruplama",
        "Off: Herdr's own flat list, managed config block removed.",
        "Kapalı: Herdr'ın düz listesi, yönetilen config bloğu kaldırılır.",
    ),
    (
        "language",
        "Language",
        "Dil",
        "Interface language: en | tr.",
        "Arayüz dili: en | tr.",
    ),
    (
        "show_total",
        "Agent count",
        "Ajan sayısı",
        "Header shows \"label · 5\".",
        "Başlıkta \"ad · 5\".",
    ),
    (
        "show_working",
        "Working count",
        "Çalışan sayısı",
        "Header shows \"label · 2/5\" while agents work.",
        "Ajan çalışırken başlıkta \"ad · 2/5\".",
    ),
    (
        "show_sleeping",
        "Asleep count",
        "Uyuyan sayısı",
        "Header shows \"· 3 asleep\".",
        "Başlıkta \"· 3 uyuyor\".",
    ),
    (
        "background_working_only",
        "Background: working only",
        "Arka plan: yalnız çalışan",
        "Background agents show only \"· 5 working in background\", no asleep/awake counts.",
        "Arka plan ajanları için yalnız \"· 5 arkada çalışıyor\"; uyuyan/açık sayısı yok.",
    ),
    (
        "sleeping_agent_kinds",
        "Asleep agent kinds",
        "Uyuyan ajan türleri",
        "Comma separated agent kinds that count as asleep (status \"sleeping\" always does).",
        "Uyuyan sayılan ajan türleri, virgülle (\"sleeping\" durumu her zaman sayılır).",
    ),
    (
        "header_bold",
        "Bold headers",
        "Kalın başlık",
        "Group headers in bold.",
        "Grup başlıkları kalın.",
    ),
    (
        "header_color",
        "Header colour",
        "Başlık rengi",
        "auto (theme) | none | #rrggbb. ←/→ cycles presets, Enter types one.",
        "auto (tema) | none | #rrggbb. ←/→ hazır renkler, Enter ile yaz.",
    ),
    (
        "gap_line",
        "Blank line between groups",
        "Gruplar arası boş satır",
        "",
        "",
    ),
    (
        "show_tab",
        "Show tab name",
        "Sekme adını göster",
        "Dim tab name after the agent.",
        "Ajanın yanında soluk sekme adı.",
    ),
    (
        "working_first",
        "Working groups first",
        "Çalışan grup üstte",
        "",
        "",
    ),
    (
        "status_order",
        "Status order",
        "Durum sırası",
        "Order inside a group, comma separated. Missing ones follow.",
        "Grup içi sıra, virgülle. Yazılmayanlar sona eklenir.",
    ),
    (
        "hide_empty_groups",
        "Hide empty workspaces",
        "Boş workspace'leri gizle",
        "Off: workspaces without agents get a \"label · 0\" header.",
        "Kapalı: ajansız workspace'ler \"ad · 0\" başlığıyla görünür.",
    ),
    (
        "follow_focus",
        "Follow focus",
        "Odağı izle",
        "The focused agent's group moves to the top of the list.",
        "Odaktaki ajanın grubu listenin en üstüne gelir.",
    ),
    (
        "follow_messages",
        "Latest change first",
        "Son değişen üstte",
        "Among agents with the same status, the one that changed last comes first.",
        "Aynı durumdaki ajanlardan en son değişen üstte.",
    ),
    (
        "spaces_summary",
        "Spaces summary",
        "Spaces özeti",
        "Agent count next to each workspace in the spaces list (\"1/3 · 2z\").",
        "Spaces listesinde her workspace'in yanında ajan sayısı (\"1/3 · 2z\").",
    ),
    (
        "extra_counts_command",
        "Extra counts command",
        "Ek sayı komutu",
        "Shell command printing {\"label\": {\"total\", \"awake\", \"working\"}}; empty = off.",
        "{\"ad\": {\"total\", \"awake\", \"working\"}} basan kabuk komutu; boş = kapalı.",
    ),
    (
        "header_workspace",
        "Header workspace",
        "Başlık workspace'i",
        "Keep header panes inside this workspace (label prefix), hidden behind its first pane; empty = own workspace.",
        "Başlık pane'leri bu workspace'te (ad başı) ilk pane'in arkasında saklı dursun; boş = ayrı workspace.",
    ),
    (
        "only_current_group",
        "Only current workspace",
        "Yalnız bu workspace",
        "Show only the current workspace's agents (no headers).",
        "Yalnız şu anki workspace'in ajanları (başlıksız).",
    ),
];

const COLORS: &[&str] = &[
    "auto", "none", "#d2d2dc", "#bd93f9", "#8be9fd", "#50fa7b", "#ffb86c", "#ff79c6", "#f1fa8c",
];

fn field(
    key: &str,
) -> &'static (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    FIELDS.iter().find(|f| f.0 == key).expect("known field")
}

fn bool_ref<'a>(s: &'a mut Settings, key: &str) -> Option<&'a mut bool> {
    Some(match key {
        "enabled" => &mut s.enabled,
        "show_total" => &mut s.show_total,
        "show_working" => &mut s.show_working,
        "show_sleeping" => &mut s.show_sleeping,
        "background_working_only" => &mut s.background_working_only,
        "header_bold" => &mut s.header_bold,
        "gap_line" => &mut s.gap_line,
        "show_tab" => &mut s.show_tab,
        "working_first" => &mut s.working_first,
        "hide_empty_groups" => &mut s.hide_empty_groups,
        "follow_focus" => &mut s.follow_focus,
        "follow_messages" => &mut s.follow_messages,
        "only_current_group" => &mut s.only_current_group,
        "spaces_summary" => &mut s.spaces_summary,
        _ => return None,
    })
}

fn text_value(s: &Settings, key: &str) -> String {
    match key {
        "language" => s.language.t("en", "tr").into(),
        "sleeping_agent_kinds" => s.sleeping_kinds.join(", "),
        "header_color" => s.header_color.clone(),
        "extra_counts_command" => s.extra_counts_command.clone(),
        "header_workspace" => s.header_workspace.clone(),
        "status_order" => s.status_order.join(","),
        _ => String::new(),
    }
}

/// Settings that live in Herdr's config.toml (the managed block).
fn in_block(key: &str) -> bool {
    matches!(
        key,
        "enabled" | "header_bold" | "header_color" | "spaces_summary"
    )
}

struct Ui {
    cfg: Settings,
    rows: Vec<Row>,
    cur: usize,
    top: usize,
    edit: Option<String>,
    msg: String,
    preview: Vec<(bool, String)>,
    /// Screen line -> row index, for mouse clicks.
    hits: Vec<(i32, usize)>,
}

impl Ui {
    fn l(&self) -> Lang {
        self.cfg.language
    }

    fn build_rows(&mut self, workspaces: &[String]) {
        let mut rows = vec![];
        let sec = |en, tr| Row::Section(en, tr);
        rows.push(sec("General", "Genel"));
        rows.extend(["enabled", "language"].map(Row::Field));
        rows.push(sec("Headers", "Başlıklar"));
        rows.extend(
            [
                "show_total",
                "show_working",
                "show_sleeping",
                "background_working_only",
                "sleeping_agent_kinds",
                "header_bold",
                "header_color",
                "gap_line",
                "show_tab",
                "spaces_summary",
            ]
            .map(Row::Field),
        );
        rows.push(sec("Order", "Sıralama"));
        rows.extend(
            [
                "working_first",
                "status_order",
                "hide_empty_groups",
                "follow_focus",
                "follow_messages",
                "only_current_group",
            ]
            .map(Row::Field),
        );
        rows.push(sec("Integrations", "Bağlantılar"));
        rows.push(Row::Field("extra_counts_command"));
        rows.push(Row::Field("header_workspace"));
        rows.push(sec("Icons (per workspace)", "Simgeler (workspace başına)"));
        let mut labels: Vec<String> = workspaces.to_vec();
        for k in self.cfg.icons.keys() {
            if !labels.contains(k) {
                labels.push(k.clone());
            }
        }
        rows.extend(labels.into_iter().map(Row::Icon));
        let cur_row = self.rows.get(self.cur).cloned();
        self.rows = rows;
        // Stay on the same row; if it went away, stay at the same place.
        let old = self.cur.min(self.rows.len().saturating_sub(1));
        self.cur = cur_row
            .and_then(|r| self.rows.iter().position(|x| *x == r))
            .unwrap_or(old);
        if matches!(self.rows.get(self.cur), Some(Row::Section(..))) {
            self.move_cur(1);
        }
    }

    fn refresh(&mut self) {
        let (wss, preview) = match daemon::preview(&self.cfg) {
            Ok((snap, plan, _)) => {
                let wss: Vec<String> = snap
                    .workspaces
                    .iter()
                    .filter_map(|w| w["label"].as_str())
                    .filter(|l| *l != crate::groups::HEADER_LABEL)
                    .map(String::from)
                    .collect();
                (wss, preview_lines(&snap, &plan))
            }
            Err(e) => (vec![], vec![(false, format!("({e})"))]),
        };
        self.preview = preview;
        self.build_rows(&wss);
    }

    fn save(&mut self, key: &str) {
        let first = self.cfg.enabled && !config::installed();
        if let Err(e) = settings::save(&self.cfg) {
            self.msg = format!("save failed: {e}");
            return;
        }
        self.msg = self.l().t("Saved.", "Kaydedildi.").into();
        if in_block(key) || first {
            match config::apply(&self.cfg, first) {
                Ok(log) => self.msg = log.last().cloned().unwrap_or_default(),
                Err(e) => self.msg = e,
            }
        }
        if self.cfg.enabled && daemon::running_pid().is_none() {
            let _ = daemon::start();
        }
        daemon::wake();
        // Let the daemon write before the preview reads Herdr's state.
        std::thread::sleep(Duration::from_millis(150));
        self.refresh();
    }

    /// Space/Enter/←/→ on the current row. `dir` is +1 / -1 for cycling.
    fn activate(&mut self, dir: i32, typing: bool) {
        let Some(row) = self.rows.get(self.cur).cloned() else {
            return;
        };
        match row {
            Row::Section(..) => {}
            Row::Icon(label) => {
                if typing {
                    self.edit = Some(self.cfg.icons.get(&label).cloned().unwrap_or_default());
                } else if dir < 0 {
                    self.cfg.icons.remove(&label);
                    self.save("icons");
                }
            }
            Row::Field(key) => {
                if let Some(b) = bool_ref(&mut self.cfg, key) {
                    *b = !*b;
                    self.save(key);
                } else if key == "language" {
                    self.cfg.language = match self.cfg.language {
                        Lang::En => Lang::Tr,
                        Lang::Tr => Lang::En,
                    };
                    self.save(key);
                } else if key == "header_color" && !typing {
                    let i = COLORS
                        .iter()
                        .position(|c| *c == self.cfg.header_color)
                        .unwrap_or(0) as i32;
                    let n = COLORS.len() as i32;
                    self.cfg.header_color = COLORS[((i + dir).rem_euclid(n)) as usize].into();
                    self.save(key);
                } else if typing {
                    self.edit = Some(text_value(&self.cfg, key));
                }
            }
        }
    }

    fn finish_edit(&mut self, text: String) {
        let text = text.trim().to_string();
        match self.rows.get(self.cur).cloned() {
            Some(Row::Icon(label)) => {
                if text.is_empty() {
                    self.cfg.icons.remove(&label);
                } else {
                    self.cfg.icons.insert(label, text);
                }
                self.save("icons");
            }
            Some(Row::Field(key)) => {
                match key {
                    "sleeping_agent_kinds" => self.cfg.sleeping_kinds = settings::split_list(&text),
                    "status_order" => {
                        let v: Vec<String> = settings::split_list(&text)
                            .into_iter()
                            .filter(|s| settings::STATUSES.contains(&s.as_str()))
                            .collect();
                        self.cfg.status_order = if v.is_empty() {
                            Settings::default().status_order
                        } else {
                            v
                        };
                    }
                    "extra_counts_command" => self.cfg.extra_counts_command = text,
                    "header_workspace" => self.cfg.header_workspace = text,
                    "header_color" => {
                        self.cfg.header_color = if text.is_empty() { "auto".into() } else { text }
                    }
                    _ => return,
                }
                self.save(key);
            }
            _ => {}
        }
    }

    fn move_cur(&mut self, d: i32) {
        let n = self.rows.len() as i32;
        let mut i = self.cur as i32;
        loop {
            i += d;
            if i < 0 || i >= n {
                return;
            }
            if !matches!(self.rows[i as usize], Row::Section(..)) {
                self.cur = i as usize;
                return;
            }
        }
    }

    fn value_text(&self, row: &Row) -> String {
        let l = self.l();
        match row {
            Row::Section(..) => String::new(),
            Row::Icon(label) => self
                .cfg
                .icons
                .get(label)
                .cloned()
                .unwrap_or_else(|| l.t("(none)", "(yok)").into()),
            Row::Field(key) => {
                let mut c = self.cfg.clone();
                match bool_ref(&mut c, key) {
                    Some(b) => l
                        .t(
                            if *b { "on" } else { "off" },
                            if *b { "açık" } else { "kapalı" },
                        )
                        .into(),
                    None => text_value(&self.cfg, key),
                }
            }
        }
    }

    fn draw(&mut self, out: &mut impl Write) {
        let (w, h) = term_size();
        let l = self.l();
        let mut lines: Vec<String> = vec![];
        lines.push(format!(
            "\x1b[1m herdr-groups\x1b[0m \x1b[2m{}\x1b[0m",
            l.t("settings", "ayarlar")
        ));
        lines.push(String::new());
        // Fixed parts: title (2), help (2), message (1), preview (2 + n).
        let pv = self.preview.len().min(8);
        let list_h = (h as usize).saturating_sub(2 + 4 + 1 + 2 + pv).max(5);
        if self.cur < self.top {
            self.top = self.cur.saturating_sub(1);
        }
        if self.cur >= self.top + list_h {
            self.top = self.cur + 1 - list_h;
        }
        self.hits.clear();
        let label_w = 28usize;
        for (i, row) in self.rows.iter().enumerate().skip(self.top).take(list_h) {
            let y = lines.len() as i32 + 1;
            match row {
                Row::Section(en, tr) => {
                    lines.push(format!(" \x1b[38;2;189;147;249m{}\x1b[0m", l.t(en, tr)));
                }
                _ => {
                    self.hits.push((y, i));
                    let name = match row {
                        Row::Field(k) => {
                            let f = field(k);
                            l.t(f.1, f.2).to_string()
                        }
                        Row::Icon(label) => label.clone(),
                        Row::Section(..) => unreachable!(),
                    };
                    let value = if i == self.cur {
                        match &self.edit {
                            Some(e) => format!("{e}\x1b[5m_\x1b[25m"),
                            None => self.value_text(row),
                        }
                    } else {
                        self.value_text(row)
                    };
                    let name = fit(&name, label_w - 2);
                    let pad = label_w.saturating_sub(cell_width(&name) + 2);
                    let line = fit(
                        &format!("  {name}{} {value}", " ".repeat(pad)),
                        w as usize - 1,
                    );
                    if i == self.cur {
                        lines.push(format!("\x1b[7m{}\x1b[0m", line));
                    } else {
                        lines.push(line);
                    }
                }
            }
        }
        while lines.len() < 2 + list_h {
            lines.push(String::new());
        }
        let help = match self.rows.get(self.cur) {
            Some(Row::Field(k)) => {
                let f = field(k);
                l.t(f.3, f.4).to_string()
            }
            Some(Row::Icon(_)) => l
                .t(
                    "Enter: type an icon, emoji or character (empty = none). ←: remove.",
                    "Enter: simge, emoji ya da karakter yaz (boş = yok). ←: kaldır.",
                )
                .to_string(),
            _ => String::new(),
        };
        let mut help_lines = wrap(&help, w as usize - 2);
        help_lines.resize(2, String::new());
        for hl in help_lines.iter().take(2) {
            lines.push(format!(" \x1b[2m{}\x1b[0m", fit(hl, w as usize - 2)));
        }
        lines.push(format!(
            " \x1b[2m{}\x1b[0m",
            l.t(
                "↑↓ move  space/←→ change  enter edit  q close",
                "↑↓ gez  boşluk/←→ değiştir  enter düzenle  q kapat"
            )
        ));
        lines.push(format!(
            " \x1b[38;2;80;250;123m{}\x1b[0m",
            fit(&self.msg, w as usize - 2)
        ));
        lines.push(String::new());
        lines.push(format!(" \x1b[1m{}\x1b[0m", l.t("Preview", "Önizleme")));
        for (bold, text) in self.preview.iter().take(pv) {
            let t = fit(text, w as usize - 4);
            if *bold {
                lines.push(format!("   \x1b[1m{t}\x1b[0m"));
            } else {
                lines.push(format!("   {t}"));
            }
        }
        let mut buf = String::from("\x1b[?2026h\x1b[H");
        for (i, line) in lines.iter().enumerate().take(h as usize) {
            buf.push_str(&format!("\x1b[{};1H{line}\x1b[K", i + 1));
        }
        buf.push_str("\x1b[J\x1b[?2026l");
        let _ = out.write_all(buf.as_bytes());
        let _ = out.flush();
    }
}

/// The sidebar as the current settings would draw it (text only).
fn preview_lines(snap: &daemon::Snapshot, plan: &crate::groups::Plan) -> Vec<(bool, String)> {
    let mut rows: Vec<(&String, &String)> = plan
        .tokens
        .iter()
        .filter_map(|(p, t)| Some((t["gk"].as_ref()?, p)))
        .collect();
    rows.sort();
    let mut out = vec![];
    for (gk, pane) in rows {
        if gk == "9" {
            continue;
        }
        let tok = &plan.tokens[pane];
        if let Some(g) = &tok["grp"] {
            out.push((
                true,
                if g == "\u{200b}" {
                    String::new()
                } else {
                    g.clone()
                },
            ));
            continue;
        }
        let a = snap
            .agents
            .iter()
            .find(|a| a["pane_id"].as_str() == Some(pane));
        let name = a
            .and_then(|a| {
                a["name"]
                    .as_str()
                    .or(a["display_agent"].as_str())
                    .or(a["agent"].as_str())
            })
            .unwrap_or("?");
        let dot = match a.and_then(|a| a["agent_status"].as_str()) {
            Some("working") => "\x1b[38;2;241;250;140m●\x1b[39m",
            Some("blocked") => "\x1b[38;2;255;85;85m●\x1b[39m",
            Some("done") => "\x1b[38;2;139;233;253m●\x1b[39m",
            Some("idle") => "\x1b[38;2;80;250;123m●\x1b[39m",
            _ => "\x1b[2m●\x1b[22m",
        };
        let tab = tok["tabk"]
            .as_deref()
            .map(|t| format!(" \x1b[2m{t}\x1b[22m"))
            .unwrap_or_default();
        out.push((false, format!("{dot} {name}{tab}")));
    }
    if out.is_empty() {
        out.push((false, "-".into()));
    }
    out
}

/// Word-wrap plain text to `w` cells.
fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    for word in s.split(' ') {
        if !cur.is_empty() && cell_width(&cur) + 1 + cell_width(word) > w {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Cut `s` to `w` cells (ANSI escapes count as zero width).
fn fit(s: &str, w: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    let mut esc = false;
    for c in s.chars() {
        if esc {
            out.push(c);
            if c.is_ascii_alphabetic() {
                esc = false;
            }
            continue;
        }
        if c == '\x1b' {
            esc = true;
            out.push(c);
            continue;
        }
        let cw = cell_width(c.encode_utf8(&mut [0; 4]));
        if used + cw > w {
            out.push('…');
            out.push_str("\x1b[0m");
            break;
        }
        used += cw;
        out.push(c);
    }
    out
}

fn term_size() -> (i32, i32) {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) };
    (ws.ws_col.max(40) as i32, ws.ws_row.max(12) as i32)
}

struct Raw(libc::termios);
impl Raw {
    fn enter() -> Raw {
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        unsafe { libc::tcgetattr(0, &mut t) };
        let orig = t;
        unsafe {
            libc::cfmakeraw(&mut t);
            libc::tcsetattr(0, libc::TCSANOW, &t)
        };
        print!("\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h");
        let _ = std::io::stdout().flush();
        Raw(orig)
    }
}
impl Drop for Raw {
    fn drop(&mut self) {
        print!("\x1b[?1006l\x1b[?1000l\x1b[?25h\x1b[?1049l");
        let _ = std::io::stdout().flush();
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.0) };
    }
}

fn read_input(timeout_ms: i32) -> Vec<u8> {
    let mut pfd = libc::pollfd {
        fd: 0,
        events: libc::POLLIN,
        revents: 0,
    };
    if unsafe { libc::poll(&mut pfd, 1, timeout_ms) } <= 0 {
        return vec![];
    }
    let mut buf = [0u8; 256];
    match std::io::stdin().read(&mut buf) {
        Ok(n) => buf[..n].to_vec(),
        Err(_) => vec![],
    }
}

pub fn run() -> Result<(), String> {
    let mut ui = Ui {
        cfg: settings::load(),
        rows: vec![],
        cur: 1,
        top: 0,
        edit: None,
        msg: String::new(),
        preview: vec![],
        hits: vec![],
    };
    ui.msg = ui
        .l()
        .t(
            "Changes are saved and applied right away.",
            "Değişiklikler hemen kaydedilir ve uygulanır.",
        )
        .into();
    ui.refresh();
    let _raw = Raw::enter();
    let mut out = std::io::stdout();
    let mut last = Instant::now();
    loop {
        ui.draw(&mut out);
        let inp = read_input(500);
        if last.elapsed() > Duration::from_secs(2) && ui.edit.is_none() {
            ui.refresh();
            last = Instant::now();
        }
        if inp.is_empty() {
            continue;
        }
        let s = String::from_utf8_lossy(&inp).to_string();
        if let Some(mut e) = ui.edit.take() {
            if s == "\x1b" {
                continue; // cancel
            }
            if s.starts_with('\x1b') {
                ui.edit = Some(e);
                continue;
            }
            let mut done = false;
            for c in s.chars() {
                match c {
                    '\r' | '\n' => {
                        done = true;
                        break;
                    }
                    '\x7f' | '\x08' => {
                        e.pop();
                    }
                    '\x15' => e.clear(),
                    c if !c.is_control() => e.push(c),
                    _ => {}
                }
            }
            if done {
                ui.finish_edit(e);
            } else {
                ui.edit = Some(e);
            }
            continue;
        }
        if let Some(rest) = s.strip_prefix("\x1b[<") {
            // SGR mouse: ESC [ < b ; x ; y M
            let end = rest.find(['M', 'm']).unwrap_or(rest.len());
            let press = rest[end..].starts_with('M');
            let n: Vec<i32> = rest[..end]
                .split(';')
                .filter_map(|t| t.parse().ok())
                .collect();
            if press && n.len() == 3 {
                match n[0] {
                    0 => {
                        if let Some(&(_, i)) = ui.hits.iter().find(|(y, _)| *y == n[2]) {
                            let again = i == ui.cur;
                            ui.cur = i;
                            if again {
                                ui.activate(1, false);
                            }
                        }
                    }
                    64 => ui.move_cur(-1),
                    65 => ui.move_cur(1),
                    _ => {}
                }
            }
            continue;
        }
        match s.as_str() {
            "\x1b" | "q" | "\x03" => break,
            "\x1b[A" | "k" => ui.move_cur(-1),
            "\x1b[B" | "j" => ui.move_cur(1),
            "\x1b[C" | "l" => ui.activate(1, false),
            "\x1b[D" | "h" => ui.activate(-1, false),
            " " => ui.activate(1, false),
            "\r" | "\n" => ui.activate(1, true),
            _ => {}
        }
    }
    Ok(())
}
