//! The background process: polls Herdr, writes tokens, keeps the header
//! workspace in shape and redirects clicks on headers. One per session.

use crate::groups::{self, empty_tokens, Plan, Tokens, HEADER_AGENT, HEADER_LABEL};
use crate::herdr;
use crate::settings::{self, Settings};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Metadata/view source. Herdr only accepts `plugin:<id>` views from an
/// installed plugin; HERDR_GROUPS_SOURCE overrides it for running unlinked
/// (development, test sessions).
fn source() -> &'static str {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        std::env::var("HERDR_GROUPS_SOURCE")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "plugin:herdr-groups".into())
    })
}
const POLL: Duration = Duration::from_secs(2);
/// Give up when the server has not answered for this long.
const GIVE_UP: Duration = Duration::from_secs(30);

static STOP: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}
extern "C" fn on_wake(_: libc::c_int) {
    WAKE.store(true, Ordering::SeqCst);
}

// ---- per-session state files ----------------------------------------------

fn state_dir() -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    let d = PathBuf::from(home).join(".local/state/herdr-groups");
    std::fs::create_dir_all(&d).ok();
    d
}

/// Stable short key for the session socket (FNV-1a, no extra crates).
fn session_key() -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in herdr::socket_path().to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:010x}", h & 0xff_ffff_ffff)
}

fn pid_file() -> PathBuf {
    state_dir().join(format!("groups-{}.pid", session_key()))
}

pub fn log(msg: &str) {
    use std::io::Write;
    let p = state_dir().join(format!("groups-{}.log", session_key()));
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
    {
        let t = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "{t} {msg}");
    }
}

pub fn running_pid() -> Option<i32> {
    let pid: i32 = std::fs::read_to_string(pid_file())
        .ok()?
        .trim()
        .parse()
        .ok()?;
    (pid > 0 && unsafe { libc::kill(pid, 0) } == 0).then_some(pid)
}

/// Ask a running daemon to re-read its settings now.
pub fn wake() {
    if let Some(pid) = running_pid() {
        unsafe { libc::kill(pid, libc::SIGUSR1) };
    }
}

// ---- herdr calls --------------------------------------------------------------

fn report(pane: &str, tokens: &Tokens) -> Result<(), String> {
    let t: serde_json::Map<String, Value> = tokens
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                v.clone().map(Value::String).unwrap_or(Value::Null),
            )
        })
        .collect();
    herdr::call(
        "pane.report_metadata",
        json!({"pane_id": pane, "source": source(), "tokens": t}),
    )
    .map(|_| ())
}

/// The view params: sort by group key, optionally by Herdr's own
/// `state_change_seq` (latest change first), then by our full key.
pub fn view_params(cfg: &Settings) -> Value {
    let mut sort = vec![json!({"field": {"token": "gg"}, "order": "asc"})];
    if cfg.follow_messages {
        sort.push(json!({"field": "state_change_seq", "order": "desc"}));
    }
    sort.push(json!({"field": {"token": "gk"}, "order": "asc"}));
    let mut p = json!({"source": source(), "label": "groups", "sort": sort});
    if cfg.only_current_group {
        // Header entries live in their own workspace, so they drop out too.
        p["filter"] = json!({"op": "eq", "field": "workspace_id",
                             "value": {"context": "current_workspace_id"}});
    }
    p
}

fn set_view(cfg: &Settings) -> Result<(), String> {
    herdr::call("agent.view.set", view_params(cfg)).map(|_| ())
}

/// Workspace token `$gsum` (the spaces-list agent summary); None clears it.
fn report_space(wid: &str, text: Option<&str>) -> Result<(), String> {
    herdr::call(
        "workspace.report_metadata",
        json!({"workspace_id": wid, "source": source(), "tokens": {"gsum": text}}),
    )
    .map(|_| ())
}

/// Make a header pane show an empty screen (no prompt, no cursor). Clicking a
/// header focuses its pane for one frame before the redirect lands; a blank
/// pane makes that frame barely visible. Returns true once it is blank.
fn blank(pane: &str) -> bool {
    let info = herdr::call("pane.process_info", json!({"pane_id": pane}));
    let sleeping = info
        .as_ref()
        .ok()
        .and_then(|r| {
            r["process_info"]["foreground_processes"]
                .as_array()
                .cloned()
        })
        .unwrap_or_default()
        .iter()
        .any(|p| p["name"].as_str().is_some_and(|n| n.ends_with("sleep")));
    if sleeping {
        return true;
    }
    let text = " stty -echo; printf '\\033[?25l\\033[2J\\033[H'; exec sleep 2147483647";
    let sent =
        herdr::call("pane.send_input", json!({"pane_id": pane, "text": text})).and_then(|_| {
            herdr::call(
                "pane.send_input",
                json!({"pane_id": pane, "keys": ["Enter"]}),
            )
        });
    match sent {
        Ok(_) => true,
        Err(e) => {
            log(&format!("blanking header pane {pane}: {e}"));
            false
        }
    }
}

// ---- extra counts ---------------------------------------------------------

fn extras_file() -> PathBuf {
    state_dir().join(format!("groups-{}-extra.json", session_key()))
}

/// Last output of `extra_counts_command` (empty when the setting is off).
pub fn load_extras(cfg: &Settings) -> groups::Extras {
    if cfg.extra_counts_command.trim().is_empty() {
        return groups::Extras::new();
    }
    std::fs::read_to_string(extras_file())
        .map(|s| groups::parse_extras(&s))
        .unwrap_or_default()
}

/// Run `extra_counts_command` every 10 s (5 s timeout) and cache its output,
/// so a slow command never holds up the main loop.
fn extras_watch() {
    while !STOP.load(Ordering::SeqCst) {
        let cmd = settings::load().extra_counts_command;
        if !cmd.trim().is_empty() {
            match run_with_timeout(&cmd, Duration::from_secs(5)) {
                Ok(out) => {
                    let _ = std::fs::write(extras_file(), out);
                }
                Err(e) => log(&format!("extra_counts_command: {e}")),
            }
        }
        let end = Instant::now() + Duration::from_secs(10);
        while !STOP.load(Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn run_with_timeout(cmd: &str, limit: Duration) -> Result<String, String> {
    use std::io::Read;
    let mut child = Command::new("sh")
        .args(["-c", cmd])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                let mut out = String::new();
                if let Some(mut o) = child.stdout.take() {
                    let _ = o.read_to_string(&mut out);
                }
                return if status.success() {
                    Ok(out)
                } else {
                    Err(format!("exit {status}"))
                };
            }
            None if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Where the header panes live: (workspace, hosted). Hosted means inside a
/// workspace the user already has (setting `header_workspace`, a label
/// prefix), zoomed away behind its first pane, so no extra row shows up in
/// the spaces list. Otherwise a workspace of our own (HEADER_LABEL).
fn header_place(workspaces: &[Value]) -> Option<(String, bool)> {
    let host = settings::load().header_workspace;
    let host = host.trim();
    if !host.is_empty() {
        let hit = workspaces.iter().find(|w| {
            w["label"]
                .as_str()
                .is_some_and(|l| l != HEADER_LABEL && l.starts_with(host))
        });
        if let Some(id) = hit.and_then(|w| w["workspace_id"].as_str()) {
            return Some((id.to_string(), true));
        }
    }
    workspaces
        .iter()
        .find(|w| w["label"].as_str() == Some(HEADER_LABEL))
        .and_then(|w| w["workspace_id"].as_str())
        .map(|id| (id.to_string(), false))
}

/// Header panes of `ws` in drawing order, plus (when hosted) the host's own
/// first pane, which the headers hide behind.
/// Metadata tokens herdr-groups itself reports on panes.
const OWN_TOKENS: &[&str] = &["grp", "tabk", "gg", "gk", "gsum"];

fn header_panes(ws: &str, hosted: bool) -> Result<(Vec<String>, Option<String>), String> {
    let all: Vec<Value> = herdr::list("pane.list", "panes")?
        .into_iter()
        .filter(|p| p["workspace_id"].as_str() == Some(ws))
        .collect();
    let panes: Vec<String> = all
        .iter()
        .filter_map(|p| p["pane_id"].as_str().map(String::from))
        .collect();
    if !hosted {
        return Ok((panes, None));
    }
    let kinds: HashMap<String, String> = herdr::list("agent.list", "agents")?
        .iter()
        .filter_map(|a| Some((a["pane_id"].as_str()?.into(), a["agent"].as_str()?.into())))
        .collect();
    let is_header = |p: &String| kinds.get(p).map(String::as_str) == Some(HEADER_AGENT);
    // The host pane is the workspace's own pane in the headers' tab. Panes other
    // plugins dock there (a file explorer, say) carry that plugin's metadata
    // tokens; never pick one of those, or it gets zoomed over everything.
    let header_tab = all
        .iter()
        .find(|p| {
            p["pane_id"]
                .as_str()
                .is_some_and(|id| is_header(&id.to_string()))
        })
        .and_then(|p| p["tab_id"].as_str());
    let foreign = |p: &Value| {
        p["tokens"]
            .as_object()
            .is_some_and(|t| t.keys().any(|k| !OWN_TOKENS.contains(&k.as_str())))
    };
    let candidates = || {
        all.iter().filter(|p| {
            p["pane_id"]
                .as_str()
                .is_some_and(|id| !is_header(&id.to_string()))
        })
    };
    let home = candidates()
        .filter(|p| header_tab.is_none() || p["tab_id"].as_str() == header_tab)
        .find(|p| !foreign(p))
        .or_else(|| candidates().find(|p| !foreign(p)))
        .or_else(|| candidates().next())
        .and_then(|p| p["pane_id"].as_str().map(String::from));
    Ok((
        panes.iter().filter(|p| is_header(p)).cloned().collect(),
        home,
    ))
}

fn report_header(pane: &str) -> Result<(), String> {
    herdr::call(
        "pane.report_agent",
        json!({"pane_id": pane, "source": source(), "agent": HEADER_AGENT, "state": "unknown"}),
    )
    .map(|_| ())
}

/// Zoom the host pane, but only when it is not zoomed and focused in its tab
/// already: Herdr's pane.zoom also switches to that pane's workspace, so
/// calling it every round pulled the user back from wherever they had clicked.
fn zoom_home(home: &str) -> Result<(), String> {
    let layout = herdr::call("pane.layout", json!({"pane_id": home}))?;
    let l = &layout["layout"];
    if l["zoomed"].as_bool() == Some(true) && l["focused_pane_id"].as_str() == Some(home) {
        return Ok(());
    }
    herdr::call("pane.zoom", json!({"pane_id": home, "mode": "on"})).map(|_| ())
}

/// Hosted: the header panes sit in a column right of the host's first pane,
/// which stays zoomed so only it shows.
fn ensure_hosted(ws: &str, want: usize) -> Result<(Vec<String>, Option<String>), String> {
    let (mut panes, home) = header_panes(ws, true)?;
    let home = home.ok_or("header workspace has no pane of its own")?;
    while panes.len() < want {
        let (target, dir, ratio) = match panes.last() {
            Some(last) => (last.clone(), "down", Value::Null),
            None => (home.clone(), "right", json!(0.97)),
        };
        let r = herdr::call(
            "pane.split",
            json!({"direction": dir, "target_pane_id": target, "ratio": ratio, "focus": false}),
        )?;
        let id = r["pane"]["pane_id"].as_str().ok_or("pane.split: no id")?;
        report_header(id)?;
        panes = header_panes(ws, true)?.0;
    }
    while panes.len() > want {
        herdr::call("pane.close", json!({"pane_id": panes.last()}))?;
        panes = header_panes(ws, true)?.0;
    }
    zoom_home(&home)?;
    Ok((panes, Some(home)))
}

/// Make the header workspace hold exactly `need` panes (at least one), all
/// reported as HEADER_AGENT. Only ever touches our own workspace, never
/// steals focus.
fn ensure_headers(
    place: Option<(String, bool)>,
    need: usize,
    agents: &[Value],
) -> Result<(String, Vec<String>, Option<String>), String> {
    if let Some((ws, true)) = &place {
        let (panes, home) = ensure_hosted(ws, need.max(1))?;
        return Ok((ws.clone(), panes, home));
    }
    let ws = match place.map(|(w, _)| w) {
        Some(w) => w,
        None => {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
            let r = herdr::call(
                "workspace.create",
                json!({"label": HEADER_LABEL, "cwd": home, "focus": false}),
            )?;
            let w = r["workspace"]["workspace_id"]
                .as_str()
                .ok_or("workspace.create: no id")?
                .to_string();
            log(&format!("header workspace created: {w}"));
            w
        }
    };
    let want = need.max(1);
    let mut panes = header_panes(&ws, false)?.0;
    while panes.len() < want {
        let last = panes.last().ok_or("header workspace has no panes")?;
        herdr::call(
            "pane.split",
            json!({"direction": "down", "target_pane_id": last, "focus": false}),
        )?;
        panes = header_panes(&ws, false)?.0;
    }
    while panes.len() > want {
        herdr::call("pane.close", json!({"pane_id": panes.last()}))?;
        panes = header_panes(&ws, false)?.0;
    }
    let kind: HashMap<&str, &str> = agents
        .iter()
        .filter_map(|a| Some((a["pane_id"].as_str()?, a["agent"].as_str()?)))
        .collect();
    for p in &panes {
        if kind.get(p.as_str()) != Some(&HEADER_AGENT) {
            herdr::call(
                "pane.report_agent",
                json!({"pane_id": p, "source": source(), "agent": HEADER_AGENT, "state": "unknown"}),
            )?;
        }
    }
    Ok((ws, panes, None))
}

pub fn close_headers() {
    let place = herdr::list("workspace.list", "workspaces")
        .ok()
        .and_then(|w| header_place(&w));
    match place {
        Some((ws, true)) => {
            // Hosted: close only our header panes, never the user's workspace.
            if let Ok((panes, home)) = header_panes(&ws, true) {
                for p in panes {
                    let _ = herdr::call("pane.close", json!({"pane_id": p}));
                }
                if let Some(h) = home {
                    let _ = herdr::call("pane.zoom", json!({"pane_id": h, "mode": "off"}));
                }
                log(&format!("header panes closed in {ws}"));
            }
        }
        Some((ws, false)) => match herdr::call("workspace.close", json!({"workspace_id": ws})) {
            Ok(_) => log(&format!("header workspace closed: {ws}")),
            Err(e) => log(&format!("closing header workspace: {e}")),
        },
        None => {}
    }
}

/// Clear our sort view and every token we own, on every pane.
pub fn clear_all() {
    if let Err(e) = herdr::call("agent.view.clear", json!({"source": source()})) {
        log(&format!("view.clear: {e}"));
    }
    let empty = empty_tokens();
    for p in herdr::list("pane.list", "panes").unwrap_or_default() {
        if let Some(id) = p["pane_id"].as_str() {
            let _ = report(id, &empty);
        }
    }
    for w in herdr::list("workspace.list", "workspaces").unwrap_or_default() {
        if let Some(id) = w["workspace_id"].as_str() {
            let _ = report_space(id, None);
        }
    }
}

pub struct Snapshot {
    pub agents: Vec<Value>,
    pub workspaces: Vec<Value>,
    pub tabs: Vec<Value>,
}

pub fn snapshot() -> Result<Snapshot, String> {
    Ok(Snapshot {
        agents: herdr::list("agent.list", "agents")?,
        workspaces: herdr::list("workspace.list", "workspaces")?,
        tabs: herdr::list("tab.list", "tabs")?,
    })
}

/// What the sidebar would show right now (used by the settings preview).
pub fn preview(cfg: &Settings) -> Result<(Snapshot, Plan, Option<String>), String> {
    let snap = snapshot()?;
    let place = header_place(&snap.workspaces);
    let ws = place.as_ref().map(|(w, _)| w.clone());
    let panes = match &place {
        Some((w, hosted)) => header_panes(w, *hosted)?.0,
        None => vec![],
    };
    let extra = load_extras(cfg);
    let plan = groups::compute(
        &snap.agents,
        &snap.workspaces,
        &snap.tabs,
        ws.as_deref(),
        &panes,
        &groups::Ctx::new(cfg, &extra),
    );
    Ok((snap, plan, ws))
}

// ---- click redirect -------------------------------------------------------

/// State shared between the main loop and the focus watcher.
#[derive(Default)]
struct Shared {
    /// Header/gap pane -> workspace to send the user to.
    redirect: HashMap<String, String>,
    header_ws: Option<String>,
    /// Hosted mode: the host's own pane the headers hide behind.
    home: Option<String>,
    /// Workspace of the last focused agent pane (for follow_focus).
    focused_ws: Option<String>,
}

type SharedRef = Arc<Mutex<Shared>>;

/// First string under `key` anywhere in the event (its shape varies a bit
/// between the event envelope and the payload).
fn find_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    match v {
        Value::Object(m) => {
            if let Some(p) = m.get(key).and_then(Value::as_str) {
                return Some(p);
            }
            m.values().find_map(|x| find_str(x, key))
        }
        Value::Array(a) => a.iter().find_map(|x| find_str(x, key)),
        _ => None,
    }
}

/// Listen for pane.focused: a click on a header or gap entry focuses a pane
/// in the header workspace; send the user to that group's workspace instead.
fn focus_watch(shared: SharedRef) {
    while !STOP.load(Ordering::SeqCst) {
        let res = (|| -> Result<(), String> {
            let mut s = herdr::connect(Some(Duration::from_secs(1)))?;
            herdr::send(
                &mut s,
                "herdr-groups-focus",
                "events.subscribe",
                json!({"subscriptions": [{"type": "pane.focused"}]}),
            )?;
            let mut r = BufReader::new(s);
            let mut line = String::new();
            while !STOP.load(Ordering::SeqCst) {
                line.clear();
                match r.read_line(&mut line) {
                    Ok(0) => return Ok(()),
                    Ok(_) => {}
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        // Partial lines stay in `line`'s buffer only on success,
                        // so a timeout here just means no event yet.
                        continue;
                    }
                    Err(e) => return Err(e.to_string()),
                }
                let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let Some(pane) = find_str(&msg, "pane_id") else {
                    continue;
                };
                let ws = find_str(&msg, "workspace_id").map(String::from);
                let (target, home) = {
                    let Ok(mut sh) = shared.lock() else { continue };
                    let target = sh.redirect.get(pane).cloned();
                    let home = sh.home.clone();
                    if target.is_none() && ws.is_some() && ws != sh.header_ws {
                        sh.focused_ws = ws;
                        WAKE.store(true, Ordering::SeqCst);
                    }
                    (target, home)
                };
                if let Some(ws) = target {
                    // Hosted: give focus back to the host's own pane first, so
                    // opening that workspace later shows it, not a header.
                    if let Some(h) = home {
                        let _ = herdr::call("pane.focus", json!({"pane_id": h}));
                        let _ = herdr::call("pane.zoom", json!({"pane_id": h, "mode": "on"}));
                    }
                    if let Err(e) = herdr::call("workspace.focus", json!({"workspace_id": ws})) {
                        log(&format!("focus redirect: {e}"));
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = res {
            log(&format!("focus watcher: {e}"));
        }
        sleep_until_stop(Duration::from_secs(2));
    }
}

fn sleep_until_stop(d: Duration) {
    let end = Instant::now() + d;
    while !STOP.load(Ordering::SeqCst) && !WAKE.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---- main loop ----------------------------------------------------------------

/// Minimum time between two follow_focus reorders, so the list does not
/// jump under the mouse while the user clicks around in the sidebar.
const PIN_SETTLE: Duration = Duration::from_secs(1);

/// The group kept on top by follow_focus.
struct Pin {
    ws: Option<String>,
    changed: Instant,
}

impl Pin {
    /// Take the focused workspace as the new pin, unless it is already the
    /// top group (no reorder needed) or the last change was too recent.
    /// Returns how long to wait before trying again, if anything is pending.
    fn update(&mut self, wanted: Option<String>, top: Option<&String>) -> Option<Duration> {
        if wanted.is_none() || wanted == self.ws || wanted.as_ref() == top {
            return None;
        }
        let since = self.changed.elapsed();
        if since < PIN_SETTLE {
            return Some(PIN_SETTLE - since);
        }
        self.ws = wanted;
        self.changed = Instant::now();
        None
    }
}

/// What the main loop remembers between rounds.
struct LoopState {
    /// Pane tokens as last reported, to skip unchanged writes.
    written: BTreeMap<String, Tokens>,
    /// Workspace summary tokens as last reported.
    spaces: BTreeMap<String, Option<String>>,
    /// Header panes already showing a blank screen.
    blanked: HashSet<String>,
    pin: Pin,
}

fn round(
    cfg: &Settings,
    st: &mut LoopState,
    shared: &SharedRef,
) -> Result<Option<Duration>, String> {
    let snap = snapshot()?;
    let place = header_place(&snap.workspaces);
    let ws = place.as_ref().map(|(w, _)| w.clone());
    if matches!(place, Some((_, true))) {
        // Moved into a host workspace: our own header workspace is not needed.
        if let Some(own) = snap
            .workspaces
            .iter()
            .find(|w| w["label"].as_str() == Some(HEADER_LABEL))
            .and_then(|w| w["workspace_id"].as_str())
        {
            herdr::call("workspace.close", json!({"workspace_id": own}))?;
            log(&format!("own header workspace closed: {own}"));
        }
    }
    let extra = load_extras(cfg);
    let pin = &mut st.pin;
    let compute = |hws: Option<&str>, panes: &[String], pinned: Option<&str>| {
        let ctx = groups::Ctx {
            cfg,
            pinned,
            extra: &extra,
        };
        groups::compute(&snap.agents, &snap.workspaces, &snap.tabs, hws, panes, &ctx)
    };
    let mut retry = None;
    if cfg.follow_focus {
        let wanted = shared.lock().ok().and_then(|s| s.focused_ws.clone());
        let current = compute(ws.as_deref(), &[], pin.ws.as_deref());
        retry = pin.update(wanted, current.order.first());
    } else {
        pin.ws = None;
    }
    let need = if cfg.only_current_group {
        1 // headers are filtered out in this mode; keep the workspace minimal
    } else {
        compute(ws.as_deref(), &[], pin.ws.as_deref()).need
    };
    let (ws, panes, home) = ensure_headers(place, need, &snap.agents)?;
    for p in &panes {
        if !st.blanked.contains(p) && blank(p) {
            st.blanked.insert(p.clone());
        }
    }
    st.blanked.retain(|p| panes.contains(p));
    let plan = compute(Some(&ws), &panes, pin.ws.as_deref());
    // Focus landing on the header workspace any other way (e.g. from the
    // spaces list) goes to the first group too; never strand the user there.
    let fallback = plan.redirect.values().next().cloned();
    if let Ok(mut sh) = shared.lock() {
        sh.header_ws = Some(ws.clone());
        sh.home = home.clone();
        sh.redirect = plan.redirect.clone();
        if let Some(f) = fallback {
            for p in &panes {
                sh.redirect.entry(p.clone()).or_insert_with(|| f.clone());
            }
        }
    }
    let written = &mut st.written;
    for (pid, tok) in &plan.tokens {
        if written.get(pid) != Some(tok) {
            report(pid, tok)?;
            written.insert(pid.clone(), tok.clone());
        }
    }
    let gone: Vec<String> = written
        .keys()
        .filter(|p| !plan.tokens.contains_key(*p))
        .cloned()
        .collect();
    for p in gone {
        let _ = report(&p, &empty_tokens());
        written.remove(&p);
    }
    // Agent summary next to each workspace in the spaces list.
    let summary = if cfg.spaces_summary {
        groups::spaces_summary(&snap.agents, &snap.workspaces, Some(&ws), cfg)
    } else {
        snap.workspaces
            .iter()
            .filter_map(|w| Some((w["workspace_id"].as_str()?.to_string(), None)))
            .collect()
    };
    for (wid, text) in &summary {
        if st.spaces.get(wid) != Some(text) {
            report_space(wid, text.as_deref())?;
            st.spaces.insert(wid.clone(), text.clone());
        }
    }
    st.spaces.retain(|w, _| summary.contains_key(w));
    // Every round: Herdr resets the view when the config is reloaded.
    set_view(cfg)?;
    Ok(retry)
}

pub fn run(once: bool) {
    unsafe {
        libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_term as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR1, on_wake as *const () as libc::sighandler_t);
    }
    log(&format!(
        "started pid={} socket={}",
        std::process::id(),
        herdr::socket_path().display()
    ));
    let shared: SharedRef = Arc::default();
    if !once {
        let s = shared.clone();
        std::thread::spawn(move || focus_watch(s));
    }
    if !once {
        std::thread::spawn(extras_watch);
    }
    let mut st = LoopState {
        written: BTreeMap::new(),
        spaces: BTreeMap::new(),
        blanked: HashSet::new(),
        pin: Pin {
            ws: None,
            changed: Instant::now() - PIN_SETTLE,
        },
    };
    let mut last_ok = Instant::now();
    let mut active = true; // assume something to clear on a disabled start
    while !STOP.load(Ordering::SeqCst) {
        WAKE.store(false, Ordering::SeqCst);
        let cfg = settings::load();
        let mut wait = POLL;
        let res = if cfg.enabled {
            active = true;
            round(&cfg, &mut st, &shared).map(|retry| {
                if let Some(r) = retry {
                    wait = r.min(POLL);
                }
            })
        } else {
            if active {
                // Grouping switched off: back to Herdr's own flat list.
                clear_all();
                close_headers();
                st.written.clear();
                st.spaces.clear();
                st.blanked.clear();
                if let Ok(mut sh) = shared.lock() {
                    *sh = Shared::default();
                }
                active = false;
            }
            herdr::call("agent.list", json!({})).map(|_| ())
        };
        match res {
            Ok(()) => last_ok = Instant::now(),
            Err(e) => {
                log(&format!("round failed: {e}"));
                if last_ok.elapsed() > GIVE_UP {
                    log("server not answering, exiting");
                    return;
                }
            }
        }
        if once {
            return;
        }
        sleep_until_stop(wait);
    }
    clear_all();
    close_headers();
    log("stopped, tokens cleared, header workspace closed");
}

/// `--run`: the daemon itself, guarded by a per-session flock so two hooks
/// starting at the same moment cannot run two daemons.
pub fn run_locked() {
    use std::os::fd::AsRawFd;
    let lock_path = pid_file().with_extension("pid.lock");
    let Ok(lock) = std::fs::File::create(&lock_path) else {
        return;
    };
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return;
    }
    let me = std::process::id().to_string();
    let _ = std::fs::write(pid_file(), &me);
    run(false);
    if std::fs::read_to_string(pid_file())
        .map(|s| s.trim() == me)
        .unwrap_or(false)
    {
        let _ = std::fs::remove_file(pid_file());
    }
}

/// `--start`: spawn `--run` detached, unless one is already running.
pub fn start() -> Result<(), String> {
    if running_pid().is_some() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.arg("--run")
        .env("HERDR_SOCKET_PATH", herdr::socket_path())
        .env("HERDR_GROUPS_SETTINGS", settings::path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("spawn: {e}"))
}

/// `--stop`: SIGTERM the daemon (it cleans up itself); clean up directly if
/// none is running.
pub fn stop() {
    match running_pid() {
        Some(pid) => {
            unsafe { libc::kill(pid, libc::SIGTERM) };
            for _ in 0..50 {
                if running_pid().is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        None => {
            clear_all();
            close_headers();
        }
    }
}
