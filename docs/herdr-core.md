# Running agents in the background with herdr-core

Every agent pane Herdr draws costs CPU: each time an agent prints, the terminal
and the window server redraw it. With many agents open, drawing (not the agents)
is what heats the machine. [herdr-core](https://herdr.dev) (`hc`) runs programs
in terminals that live in the background and draw nothing until you attach.

A setup that works well:

- **Herdr screen:** only the agents you actually watch (leads, coordinators).
- **herdr-core:** every other agent, headless.
- **Asleep when idle:** an idle Claude Code agent is closed cleanly and resumed
  with the same conversation when a message arrives, so it holds no memory at all
  in between (an open agent with its MCP servers is 300 MB–1 GB).

## Install

```sh
curl -fsSL https://releases.herdr.dev/core/install.sh | sh
hc --version
```

Start the core from a normal terminal or the Herdr app, **not** from inside a
Claude Code session: a core started there passes `CLAUDE_CODE_CHILD_SESSION` to
every program, Claude Code then turns transcript saving off, and `--resume`
cannot bring the conversation back.

## Basics

```sh
hc run --bg --no-parent --name api --cwd ~/code/api -- \
  claude --dangerously-skip-permissions --model claude-opus-5-5 "First task"
hc ls                      # live terminals and their status (from Claude Code itself)
hc read api --lines 60     # its screen and history
hc send api "Also do this" # type and press Enter
hc attach api              # take over; ctrl+\ detaches
hc wait api                # until it stops working; use instead of sleep loops
```

- `--no-parent`: started from another agent without it, the new one ends when
  its starter ends.
- Pass `--dangerously-skip-permissions` (if you use it) on every start; `--resume`
  does not restore the permission mode.
- With `--resume`, give the first message with `hc send` after the agent is ready;
  a message on the command line lands in the input box unsent.

## Sleep and wake: `contrib/hc-uyku`

[`contrib/hc-uyku`](../contrib/hc-uyku) (a single Python file; commands are in
Turkish) does the above with checks:

```sh
cp contrib/hc-uyku ~/.local/bin/ && chmod +x ~/.local/bin/hc-uyku
hc-uyku baslat api ~/code/api "First task"   # start, with the flags above
hc-uyku gonder api "message"                 # wakes it if asleep, then sends
hc-uyku uyut api                             # close cleanly if idle
hc-uyku uyut-bosta                           # every idle one
hc-uyku tasi-herdr api                       # move an idle Herdr agent here, same conversation
hc-uyku durum                                # list, with a manual wake command for each
hc run --bg --no-parent --keep --name hc-uyku-izle -- hc-uyku izle 30   # auto-sleep after 30 min idle
```

Before sleeping it checks that the agent is idle, that its conversation file
exists, that nothing is typed in its input box and that no background shell or
watch loop runs under it. The model comes from `HC_UYKU_MODEL`
(default `claude-opus-5-5`).

## Seeing background agents in the sidebar

Point herdr-groups' `extra_counts_command` at a command that prints
`{"workspace label": {"total": N, "awake": N, "working": N}}`; each group header
then shows `· 18 asleep · +3 awake`. The command runs every 10 seconds.

Turkish version of this guide: [herdr-core.tr.md](herdr-core.tr.md).
