# pefleet-dashboard

A read-only terminal dashboard and an offline HTML snapshot for pefleet. Both commands run directly. The companion needs no daemon of its own.

**Breaking change.** Use `pefleet-dashboard top` in place of `pefleet top` and `pefleet-dashboard html` in place of `pefleet state --html`. Update shortcuts and scripts. Core has no role in launching this package. There are no aliases, downloads or built-in fallback here. Inbox, decisions, workers and daemon operations belong to pefleet and do not require this installation.

## Install

Use a trusted checkout with Rust 1.88 or later on macOS or Linux. From its root run the following with dependencies cached locally.

```sh
cargo install --offline --locked --path .
pefleet-dashboard --version
pefleet-dashboard --help
```

Put the Cargo installation's bin directory on your PATH. Live commands use **pefleet beside the resolved dashboard executable**. For a different prefix, export an absolute trusted executable path in your shell.

```sh
export PEFLEET_DASHBOARD_CORE=/opt/pefleet/bin/pefleet
```

The override takes precedence. Invalid overrides fail. The dashboard never searches the working directory or PATH for pefleet. Use trusted installation directories and environment settings. Child processes inherit your working directory and queue selection. Empty, relative and local project PATH entries are filtered. Normal pefleet startup can run configuration, including settings for other queues in all mode. Only run live views in trusted contexts.

To upgrade or roll back, run `cargo install --offline --locked --force --path .` from the chosen reviewed revision. To remove, run `cargo uninstall pefleet-dashboard` and unset the override. This removes both views. The pefleet installation is independent.

## Terminal

```text
pefleet-dashboard top [--all | --from FILE] [--no-text] [--still] [--ascii] [--terminal-colors]
```

Run in a terminal with at least 40 columns and 8 rows. At 110 by 38 the full view adds activity and history graphs. Use --still to stop decorative motion, --ascii to skip width probing and use simple marks, --terminal-colors for the terminal palette or NO_COLOR for monochrome. Use --all to combine known queues. A slow queue keeps its place while others update.

| Keys | Action |
| --- | --- |
| Up, Down, Enter, Esc | Select, open details or overflow, go back |
| ? | Keys and legend |
| Tab | Cycle combined and individual queues |
| t, T | Longer or shorter history from 1 hour to 7 days, initially 3 hours |
| m, Ctrl-L | Toggle motion, redraw |
| d | Show committed changes for the open or selected goal in Git's pager |
| q, Ctrl-C | Quit |

**Use a private terminal.** By default top shows tool text which may contain secrets. --no-text omits --work and strips tool text even from file input. Reasons and watcher notes remain visible and can quote commands. Displayed suggested commands are never run. Only press d for trusted files and repositories. Git uses the worktree named in the data and can run programs through configuration and the pager. Diffs can also contain secrets. Changes outside committed history are excluded. Close the pager to return, then press a key if prompted.

For a local demo run `pefleet-dashboard top --from tests/texts/top-small.json --no-text`. This needs no pefleet. Supply one or more consecutive public state objects. Regular files refresh about once per second and the last complete picture stays through partial rewrites. A pipe is read once to EOF. The available history depends on the input. Keep state files private.

## HTML

```sh
view=$(mktemp -d) && pefleet-dashboard html > "$view/queue.html" && printf '%s\n' "$view/queue.html"
```

Open the printed file locally. The self-contained page needs no scripts, server or network. Regenerate it and reload to refresh. Discard partial output on failure. Delete the private file when finished. Project, goal, step and resource names remain visible. The page shows categories and dependencies and excludes command text, notes, issues, paths and embedded state. A damaged queue replaces rows with a warning. A missing daemon can leave work listed as running.

## Public CLI boundary

The dashboard launches the installed executable directly with no stdin, parses stdout and reports failures on stderr without echoing child diagnostics. For details inspect the equivalent state command privately. Compatibility depends on supported commands and JSON fields. No release-number handshake is needed. The upstream reference at 6f2deaa6 supports plain state but lacks streaming. Install a pefleet with the stream contract below for live top. Unsupported streams fail without switching to polling.

| View | pefleet arguments |
| --- | --- |
| html | `state` |
| top | `state --stream --work --span 7d` |
| top --all | `state --all --stream --work --span 7d` |

Omit --work under --no-text. HTML reads one public object with as_of, queue (name, home and problem), goals and display fields. Exit 1 with valid problem data still produces a warning page and exits 1. A readable damaged queue can return 0. Child failures preserve nonzero status, signals use 128 plus the signal number and incompatible responses fail with status 1.

Streaming accepts ordinary --span syntax (default 3h). Requesting 7d once lets the dashboard change time windows without restarting discovery. The producer holds settings for the session, flushes each JSON line with LF and exits on broken pipe. A missing queue fails at startup. Later read failures arrive as queue.problem. Single mode sends one ordinary state object per update. All mode starts with a roster in discovery order, followed by independent updates keyed by queue.home. For example, the two control records look like this.

```jsonl
{"stream":"queues","queues":[{"home":"/a","name":"A"},{"home":"/b","name":"B"}]}
{"stream":"hide","home":"/b"}
```

Core includes the current queue when present. No known queues is a startup failure. Initially inactive or newly hidden queues get hide records and remain watched. Another state object restores visibility. Silence alone never removes a queue. Unknown additional state fields are ignored. A stream ending unexpectedly is an error.

## Development

With cached crates and Python 3.9+ for the simulated terminal tests, run the following from this repository.

```sh
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo test --offline --locked
```

Tests use synthetic data, temporary executable stand-ins and pseudo-terminals. They do not use live queues. They cannot verify the installed producer or core behavior. No checkout of pefleet is required. Terminal rendering, screen and signal handling, snapshot rendering and synthetic fixtures are adapted from kadoppe/pefleet at 6f2deaa6 under the [MIT license](LICENSE).
