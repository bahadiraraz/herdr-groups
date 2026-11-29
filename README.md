<h1 align="center">herdr-groups</h1>

<p align="center"><b>Your agents, grouped by workspace.</b> herdr-groups puts the agent list in the
<a href="https://herdr.dev">Herdr</a> sidebar under one header per workspace,<br>
and keeps Herdr's own rows: the coloured status dot, the agent name and the tab.</p>

<p align="center">
  <a href="https://github.com/bahadiraraz/herdr-groups/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/bahadiraraz/herdr-groups/ci.yml?branch=main&label=CI&style=flat&logo=githubactions&logoColor=white"></a>
  <a href="https://github.com/bahadiraraz/herdr-groups/releases"><img alt="Release" src="https://img.shields.io/github/v/release/bahadiraraz/herdr-groups?style=flat&color=0797ff"></a>
  <a href="https://herdr.dev/plugins/"><img alt="Herdr plugin" src="https://img.shields.io/badge/herdr-0.9%2B-0797ff?style=flat"></a>
  <img alt="Rust" src="https://img.shields.io/badge/rust-1.87%2B-orange?style=flat&logo=rust">
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux-lightgrey?style=flat">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-0797ff?style=flat"></a>
</p>

<p align="center">
  <img src="docs/sidebar.png" alt="The Herdr sidebar with agents grouped under workspace headers such as 'api · 1/4' and 'docs · 1 · 3 asleep · +1 awake', and agent counts next to each workspace in the spaces list" width="860">
</p>

## Features

- **One header per workspace.** `api · 1/4` means one of four agents is working.
  Working groups come first, then workspaces in their usual order.
- **Herdr's own rows.** Status dots, names, colours and click targets stay exactly
  as Herdr draws them; every dot lines up in the same column.
- **Click a header** to jump to that workspace.
- **Sorted inside a group** by status: working, blocked, done, idle, unknown. Among
  agents with the same status, the one that changed last comes first.
- **Spaces summary.** Each workspace in the spaces list gets a small agent count
  (`1/3`, `2z` for asleep agents).
- **Optional extras:** an icon or emoji per workspace, follow the focused agent,
  only the current workspace, counts from agents running outside Herdr.
- **Settings popup** with a live preview. English and Turkish.
- **Leaves nothing behind.** Stop or uninstall and Herdr's flat list is back.

## Install

Requires Herdr 0.9 or newer and a Rust toolchain; the plugin builds itself with `cargo` during install.

```sh
herdr plugin install bahadiraraz/herdr-groups
herdr plugin action invoke herdr-groups.setup
```

`setup` adds a small, clearly marked block to `~/.config/herdr/config.toml` (a
backup is made first, and the result is checked with `herdr config check` before
Herdr reloads it), then starts the background process. From then on it starts
with the Herdr server by itself.

<details>
<summary>What does the config block contain?</summary>

```toml
# >>> herdr-groups (managed block, do not edit) >>>
[ui.sidebar.agents]
rows = [["state_icon", "agent", { token = "$tabk", dim = true }]]

[ui.sidebar.agents.rows_by_agent]
hermes = [[{ token = "$grp", bold = true, fg = "#d2d2dc" }]]

[ui.sidebar.spaces]
rows = [["state_icon", { token = "workspace", rules = [{ equals = "groups-headers", hide = true }] }, { token = "$gsum", dim = true }], ["branch", "git_status"]]
# <<< herdr-groups <<<
```

The colour is only set for the Dracula theme (or when you pick one). The
`[ui.sidebar.spaces]` part is left out if you already have your own. If your
config already defines `[ui.sidebar.agents]`, setup stops and changes nothing.
Nothing outside the markers is ever touched.

</details>

## Use

| Command | What it does |
|---|---|
| `herdr plugin action invoke herdr-groups.settings` | settings popup |
| `herdr plugin action invoke herdr-groups.stop` | stop; Herdr's flat list comes back, the config block stays |
| `herdr plugin action invoke herdr-groups.start` | start again |
| `herdr plugin action invoke herdr-groups.uninstall` | stop and remove the config block (backup first) |

To remove the plugin completely, run the `uninstall` action, then
`herdr plugin uninstall herdr-groups`.

The binary also works from a shell: `herdr-groups status` shows whether it is
running and which headers it would draw.

## Settings

<p align="center"><img src="docs/settings.png" alt="The herdr-groups settings popup with a live preview of the grouped list" width="520"></p>

Open the popup from Herdr's actions, or bind a key in `~/.config/herdr/config.toml`:

```toml
[[keys.command]]
key = "prefix+g"
type = "plugin_action"
command = "herdr-groups.settings"
description = "groups settings"
```

Every change is saved and applied right away, and the preview at the bottom
shows the result. Settings live in Herdr's plugin config directory
(`herdr plugin config-dir herdr-groups`) as `config.toml`. Every key is optional:

| Key | Default | |
|---|---|---|
| `enabled` | `true` | group the list; `false` brings back Herdr's flat list and removes the config block |
| `language` | `"en"` | `en` or `tr` |
| `show_total` | `true` | `api · 4` |
| `show_working` | `true` | `api · 1/4` while agents work |
| `show_sleeping` | `true` | `· 2 asleep` |
| `background_working_only` | `false` | background agents (`extra_counts_command`) show only `· 5 working in background` |
| `sleeping_agent_kinds` | `["letta"]` | agent kinds that count as asleep; status `sleeping` always does |
| `header_bold` | `true` | bold headers |
| `header_color` | `"auto"` | `auto` (theme), `none` or `#rrggbb` |
| `gap_line` | `true` | blank line between groups |
| `show_tab` | `true` | dim tab name after each agent |
| `spaces_summary` | `true` | agent count next to each workspace in the spaces list |
| `working_first` | `true` | groups with a working agent go first |
| `status_order` | `["working", "blocked", "done", "idle", "unknown"]` | order inside a group |
| `hide_empty_groups` | `true` | `false` shows workspaces without agents as `label · 0` |
| `follow_focus` | `false` | the focused agent's group moves to the top |
| `follow_messages` | `false` | among agents with the same status, the latest change comes first (rows move when an agent is clicked, since that marks it seen) |
| `only_current_group` | `false` | show only the current workspace's agents (no headers) |
| `extra_counts_command` | `""` | see below |
| `header_workspace` | `""` | keep header panes inside this workspace; see below |
| `[icons]` | | `api = "🚀"`: icon before a workspace header |

Icons can be any character or emoji, no icon font needed. They are padded to the
widest one, so labels still line up when only some workspaces have an icon.

### Agents outside Herdr

If some of your agents run elsewhere (a background runner, a remote box), point
`extra_counts_command` at a command that prints, per workspace label:

```json
{ "api": { "total": 21, "awake": 3, "working": 1 } }
```

The header then reads `api · 1/4 · 18 asleep · +3 awake (1 working)`: agents that
are not running count as asleep (together with sleeping panes in Herdr), running
ones show as `+N awake`. If two workspaces share a label, only the first one with
agents gets the counts. The command runs every 10 seconds with a 5 second timeout,
never in the way of the sidebar.

### Keeping the spaces list clean

By default the header entries live in a small workspace of their own, which shows
as a faint dot at the end of the spaces list. Set `header_workspace` to the label
(or label prefix) of a workspace you already have, and the header panes move
into it, hidden behind its first pane (that pane stays zoomed); the extra row
disappears. Opening that workspace shows its own pane as usual.

## Background agents and performance

Every agent pane Herdr draws costs CPU each time the agent prints. If you run
many agents, keep only the ones you watch on screen and run the rest headless in
[herdr-core](https://herdr.dev), asleep when idle. See
[docs/herdr-core.md](docs/herdr-core.md) (Turkish:
[docs/herdr-core.tr.md](docs/herdr-core.tr.md)) and
[`contrib/hc-uyku`](contrib/hc-uyku), a small sleep/wake helper for Claude Code
agents in herdr-core.

## How it works

Herdr 0.9 lets plugins attach tokens to panes and choose the order of the agent
list. herdr-groups uses only that:

1. **Tokens.** Every two seconds it reads the agents, workspaces and tabs over
   Herdr's socket and reports a few tokens per pane: `$tabk` (tab name), `$gg` and
   `$gk` (sort keys). `agent.view.set` sorts the list by them.
2. **Headers are their own entries.** Herdr indents every row of an entry after
   the first one, so a header written as an extra row of an agent would push that
   agent two columns to the right. Instead, the plugin keeps a small workspace
   (`groups-headers`) with one empty pane per header and per blank line, reported
   as `hermes` agents that draw only `$grp`. Every agent row is then the first row
   of its entry and lines up with the rest, and a group's last agent keeps the
   same click area as the others.
3. **Clicks.** Clicking a header focuses one of those panes; the plugin sees the
   `pane.focused` event and moves you to the group's workspace. The header panes
   show a blank screen, so the moment in between is barely visible.
4. **Clean up.** `stop` clears every token and the sort view and closes the
   header workspace. One process per Herdr session, guarded by a file lock.

## Limitations

- **The header workspace shows up** in the spaces list as a lone status dot (its
  name is hidden; Herdr does not let rules hide the dot), and in workspace pickers.
- **`hermes` is reserved.** Header entries use the `hermes` agent kind, so a real
  Hermes agent would be drawn like a header.
- **A click on a header** shows the header workspace for a single frame before the
  jump.
- **Header text is not shortened** by the plugin: Herdr cuts it to the sidebar
  width, and a wider sidebar shows more.
- **follow_focus** reorders the list at most once a second and never when the
  group is already on top, but the list can still move while you click around.
- **Emoji width** is guessed from a built-in table; an unusual emoji may be one
  cell off in some terminals.

## Building from source

```sh
git clone https://github.com/bahadiraraz/herdr-groups && cd herdr-groups
cargo build --release
herdr plugin link .        # link does not run build commands, so build first
./target/release/herdr-groups setup
```

`cargo test` covers the grouping, sorting, header text, settings and config block.

## Author

Made by **Bahadır Araz** ([@bahadiraraz](https://github.com/bahadiraraz)).

## License

[MIT](LICENSE)
