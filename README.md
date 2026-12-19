# AkhTerm

AkhTerm is a native Linux terminal built with **Rust**, **GTK 3**, and **VTE 2.91** with **zero external Cargo crates**. It unifies local shells, parallel CLI coding agents in isolated `git worktree` branches, split panes, and remote `SSH` / `tmux` sessions in one fast window, restoring your tabs, pinned titles, split layouts, and local working directories on restart.

![AkhTerm v1.0 split panes with per-pane radar headers and side-by-side Git diff](assets/screenshots/splits-v1.webp)

<details>
<summary><strong>More screenshots (Swarm Dashboard &amp; SSH / tmux tabs)</strong></summary>

<br>

![AkhTerm Swarm Dashboard showing live agent cards, output previews, quick approve, and broadcast](assets/screenshots/swarm-dashboard.webp)

![AkhTerm color-coded agent tabs beside a remote SSH tab attached to tmux](assets/screenshots/akhterm.png)

</details>

## Key Features

### Ring-0 Agent Hypervisor (v2.0.0)
- **Runtime Constitution (`.akhterm-policy.toml`):** Repository-level `PreToolUse` enforcement plane evaluated in-process over the local Unix socket (`0600`) across Claude Code, AGY, and Codex. Combines **File-Lease Enforcement** (blocks concurrent edits to files held by another live agent pane), **MI Quality Gate** (blocks edits when Maintainability Index drops below threshold), and **Command Denylist** (blocks dangerous shell patterns such as `rm -rf`, `git push --force`, `curl | sh`). Defaults to `enforce` when `.akhterm-policy.toml` is present and `warn` when absent, with timed per-pane overrides.
- **Cross-Vendor Live Session Migration (`Ctrl+Shift+M`):** Teleport an active session between `AGY`, `Claude Code`, `Codex`, and `OpenCode` without losing context. Compiles a deterministic handoff checkpoint directly from the live `transcript.jsonl` (recent user/assistant turns, modified files, git status/branch, and working directory) and boots the target vendor pre-loaded with the checkpoint.
- **Zero-Babysitting Loop & Escalation Filter (`[autopilot]`):** Opt-in autopilot rules in `.akhterm-policy.toml` that automatically stage a context-rot checkpoint (`auto_checkpoint_pct`) and inject failed PR CI logs (`auto_inject_ci_logs`) with per-pane cooldown deduplication. Separates `HandledByHypervisor` events from `NeedsHuman` alerts so desktop and mobile notifications only fire when human intervention is actually needed.
- **Hypervisor HUD (`🛡`), `akhterm-ctl policy` & Remote API v2:** Live `🛡` topbar pill and popover showing active policy gates, file leases, autopilot/migration counters, audit trail, and 1-click pane overrides (`Override active pane (2m)` / `Migrate`). Inspect or override policies from the shell via `akhterm ctl policy status|leases|audit|override --pane <id> --secs <n>` or remotely over `GET /api/v2/policy/status` (`ReadOnly`) and `POST /api/v2/policy/override` (`Approve`).

### Multi-Agent Swarm & Git Worktrees
- **Task Dispatch (`Ctrl+Shift+N`):** Fan out a multi-line prompt, local `.md` brief, or GitHub Issue across multiple CLI agents (`Codex`, `Claude Code`, `OpenCode`, `AGY`, `DeepSeek`, `Kimi`), automatically creating an isolated sibling `git worktree` (`wt/<slug>`) per agent.
- **Swarm Dashboard (`Ctrl+Shift+S`):** Overview grid of all active agent panes with ANSI-stripped output previews, 1-click **Quick Approve**, direct pane focus jump, and targeted multi-pane prompt **Broadcast** (`Escape` returns to your previous terminal).
- **1-Click Agent Worktrees (`Агенты` / `Agents`):** Run an agent directly in the current shell, or click `⎇` next to any agent to create a sibling worktree (`<repo>-wt-<agent>-<stamp>` on branch `wt/<agent>-<stamp>`) in a new tab. Install each CLI (for example, [Claude Code](https://code.claude.com/docs/en/quickstart)) on the host where the shell runs.
- **Two-Layer Git Review & Cleanup (`Git ▾` / `Ctrl+Shift+G`):** Shows active branch (`[wt]` for linked worktrees) and asynchronous dirty stats (`+ins -del` or `±files`) in the sidebar and top bar. Inspect both uncommitted working-tree changes and committed `wt/*` branch history (`merge-base..HEAD` vs `main`/`master`), open file or branch diffs in a vertical split pane, open untracked files externally, and merge or remove clean `wt/*` worktrees in one click.
- **Interactive Local & SSH Diff Review Panel (`Ctrl+Shift+B`):** Open from `Git ▾` (**Review Diff**), Command Palette, or `Ctrl+Shift+B` to inspect working-tree, staged, and branch (`merge-base..HEAD`) diffs side by side in Dark or Light Zinc, track per-file reviewed checkboxes, stage or revert individual local hunks (`Stage hunk` / `Revert hunk`), and queue inline review comments batched directly into the target local, `SSH`, or `tmux` agent prompt.

### Per-Pane Radar, Telemetry & PTY/OSC Bridge
- **Per-Pane Status Headers:** Multi-pane tabs show a compact `22 px` header on each pane with agent/process state, exit code, live elapsed turn timer (`⏱`), and context usage (`ctx`) alongside the project Maintainability Index (`MI`).
- **Attention Jump & Notifications:** `Ctrl+Shift+U` jumps straight to the next pane waiting for confirmation or holding unread output. When unfocused, AkhTerm highlights the tab and sends a desktop notification (`notify-send`) on approval prompts or long commands (`>= notify-secs`).
- **Unix Socket Control Plane, CLI API & Official Agent Hooks:** Each window exposes a private local Unix socket (`0600`) and exports `AKHTERM_SOCKET` and `AKHTERM_PANE_ID` into every pane. Run `akhterm status [--json]`, `focus`, `notify`, `send`, `open-doc`, or `hooks install` (for Claude Code and Codex CLI, plus the `ctl` alias) to automate workflows, drive authoritative agent hook states across pane headers, sidebar, and Swarm Dashboard, and focus the exact source pane by clicking desktop notifications.
- **System Resource & Battery Wattage Monitor:** Compact live status-bar widget and Dark/Light Zinc popover showing host `CPU` load and breakdown, `RAM` / `Swap` usage with focused-tab process-tree `RSS`, and laptop battery percentage, wattage (`W`), remaining time estimate (`ETA`), and health, sampled directly from `/proc` and `/sys` with zero external processes.
- **Focused context and cache:** The Tokens button follows the focused pane. For example, `ctx 40k · cache 80%` means that 80% of the latest request’s input came from the prompt cache. Open the menu for the last request, recent cache readings, and session totals. A missing counter leaves the percentage blank. Changing the SSH connection or tmux pane clears the previous reading. Direct interactive SSH on Linux matches the foreground agent using the connection ports. The background probe reuses supported connection options from the SSH client, including custom ports, identity files, and jump hosts. SSH reads use noninteractive authentication and require a known host key. Port rewriting, multiplexing, and jump hosts can prevent a match.
- **OpenCode:** Launch OpenCode from the Agents menu. AkhTerm supplies a TUI plugin that reports token counts for the displayed session. Its totals cover the assistant messages loaded by the TUI. When you set `OPENCODE_TUI_CONFIG` yourself or run OpenCode on a remote host, copy [usage.mjs](assets/opencode/usage.mjs) to that host, append its absolute path to the `plugin` array in your OpenCode `tui.json`, and restart OpenCode. For example, use `{"plugin":["/home/alice/.config/opencode/usage.mjs"]}` for an otherwise empty config.
- **Transparent `OSC 52` / `OSC 8` / `OSC 7` / `OSC 133` PTY Bridge:** User-space PTY tap over `VTE 2.91` enabling write-only `OSC 52` clipboard copy across `SSH` and `tmux` (`?` clipboard read queries are strictly blocked), streaming percent-encoding of non-ASCII UTF-8 `OSC 8` hyperlinks and `OSC 7` directory URIs (preventing C1 `0x9C` `ST` truncation on Cyrillic paths), and `OSC 133` command completion notifications.

### Splits, Tabs & Remote Sessions
- **Local & Remote Splits:** Split panes vertically (`Ctrl+Shift+D`) or horizontally (`Ctrl+Shift+E`) in the foreground directory across local shells, plain `SSH` tabs, and remote `tmux` tabs (attaching grouped `tmux` sessions so splits share server windows with independent focus).
- **Layout, Bound Agent Session & Proxy Persistence (`tabs-v2`):** Restores tab order, active tab, pinned custom titles, nested split trees, local directories, allowlisted interactive TUI/CLI apps (`nvim`, `btop`, `k9s`, `lazygit`, `tmux`, `ssh`, etc.), bound AI agent sessions (`agy --conversation`, `claude --resume`, `codex resume`, `opencode -s`, `kimi --session`, `dsh tui --resume`), and per-pane `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`/`NO_PROXY` environment across restarts. Hold-and-drag reorders tabs in both the top tab strip and the vertical sidebar, while local tabs automatically group into collapsible project folders (with `git worktree` roots merged under their primary repo and a `+` button to open a tab in that folder).
- **SSH & `tmux` Grouping:** Open plain `SSH` shells or persistent `tmux` sessions from `Профили / SSH` (which live-reloads `~/.ssh/config` and `Include` files automatically) and reconnect dropped sessions with `Ctrl+Shift+R`. Running an interactive `ssh` command inside a local tab automatically moves that tab into the `SSH` sidebar group until `ssh` exits. Split `tmux` panes support pane-bounded mouse selection without bleeding across pane borders.
- **Live Port Radar & 1-Click Managed SSH Port Forwarding (`Ports ▾`):** Discovers local listening TCP ports from `/proc/net/tcp{,6}` scoped to each tab's process tree alongside remote listening ports on active `SSH` tabs. Use the `Ports ▾` popover (or Command Palette) to start or stop collision-free `ssh -N -L` tunnels in one click, or `Ctrl+Click` a remote `localhost:<port>` link to forward and open it automatically, with clean tunnel teardown when the tab or window closes.

### Everyday Terminal Ergonomics
- **Command Palette (`Ctrl+Shift+P`):** Fuzzy launcher across open tabs, live remote `tmux` sessions, profiles, SSH hosts, agents, theme/locale switches, Settings, About, Swarm Dashboard, Task Dispatch, and Handoff briefs.
- **Scrollback Search (`Ctrl+Shift+F`):** Search active-pane output with `Enter` / `Shift+Enter`, case sensitivity (`Aa`), and PCRE2 regex (`.*`).
- **Smart Clipboard, Links & File Drop (`Ctrl+Shift+O`):** `Ctrl+C` copies selected text or sends `SIGINT` when nothing is selected; `Ctrl+V` pastes text, clipboard images, or copied files; `Ctrl+Click` opens URLs and relative `file:line` paths without interfering with left-click drag selection, and right-clicking a remote path on an `SSH` tab offers **Download from SSH**. Dropping local files, clipboard/app `PNG` images, external file-manager selections, or rows from another AkhTerm tab onto a pane shows a two-zone overlay (**Insert path / upload to `/tmp` & insert** vs **Copy / Upload to cwd**) supporting `Local↔Local`, `Local↔SSH`, and `SSH↔SSH` transfers with a live bottom-left progress and cancellation banner. The collapsible right-side **Files** drawer (`Ctrl+Shift+O` or topbar button) browses local and active `SSH` directories with Cyrillic-safe search, Markdown preview, drag-in/drag-out, file-chooser upload, and direct `SSH` downloads.
- **Markdown preview.** Right-click a Markdown path and choose **Open alongside**. In an SSH pane, AkhTerm uses the remote host and the directory reported by tmux or OSC 7. If the directory is unknown, enter the absolute remote path. The document stays open when you switch tabs. Local files reload automatically. Use **Refresh** to reread a remote file. Both accept UTF-8 text up to 2 MiB. SSH reads use key-based or other noninteractive authentication and require a known host key.
- **Copy and quote.** Search the preview with `Ctrl+F`, copy a fenced code block, or select a passage. **Insert quote** adds the path and source line numbers to the selected agent’s prompt. Check the recipient and press Enter in the agent when ready. Remote recipients need AkhTerm’s tmux title format and a recognizable foreground agent such as OpenCode. **Paste selection** still pastes plain text into the active terminal. Close the preview with `Escape`. The command palette can reopen the last Markdown path in local pane output.
- **Context Menus & Mouse Passthrough:** Right-click inside a terminal pane to copy, paste, open/copy a URL or `file:line` path, open its parent directory (**Открыть папку** / **Open Containing Folder**), forward selected text or recent output to another tab, split/close panes, or clear scrollback. `Shift + Right-Click` passes straight through to `tmux`, `vim`, and other mouse-aware TUI apps. Right-clicking a tab or sidebar row renames, duplicates, copies the local path, reconnects, or closes tabs.
- **Live Settings, Bilingual UI & Self-Updater (`Ctrl+,`):** Switch live between **Dark Zinc** and **Light Zinc** (`Ctrl+Shift+L` or `☀` / `☾`), toggle **Russian / English** UI text live, adjust font, scrollback, `OSC 52`, and notification thresholds, inspect build metadata in **About** (`akhterm --version`), and check for or install `SHA-256`-verified updates directly in-app (`About` or Command Palette **Check for Updates**).

## Keyboard & Mouse Shortcuts

### Tabs & Split Panes

| Shortcut / Gesture | Action |
| --- | --- |
| `Ctrl+Shift+T` | Open a new local tab |
| `Ctrl+Shift+W` | Close the focused split pane, or close the active tab when one pane remains |
| `Ctrl+Shift+D` / `Ctrl+Shift+E` | Split active pane vertically / horizontally (local, `SSH`, or `tmux`) |
| `Alt+Arrow` | Move focus directionally between split panes |
| `Ctrl+Shift+Z` | Toggle temporary zoom on the focused split pane |
| `Alt+1` – `Alt+9` | Select tab by position |
| `Ctrl+Shift+PageUp` / `PageDown` | Reorder the active tab (mouse drag also reorders tabs) |
| Double-click tab | Pin or reset a custom tab title that stays fixed across `cd` |
| `Ctrl+Shift+R` | Reconnect the active remote `SSH` / `tmux` tab |

### Agents, Git & Navigation

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+M` | **Migrate Session** across vendors (`AGY` / `Claude Code` / `Codex` / `OpenCode`) via deterministic checkpoint |
| `Ctrl+Shift+N` | Open multi-agent **Task Dispatch** across isolated `git worktree` branches |
| `Ctrl+Shift+S` | Toggle **Swarm Dashboard** (`Escape` returns to terminal) |
| `Ctrl+Shift+U` | Jump to the next pane waiting for approval or holding unread output |
| `Ctrl+Shift+G` | Open **Git** dirty status, branch review (`merge-base..HEAD`), diff, and worktree cleanup |
| `Ctrl+Shift+B` | Open interactive **Diff Review** panel (local & `SSH` diffs, inline comments for agent, local hunk stage/revert) |
| `Ctrl+Shift+O` | Toggle the right-side **Files** drawer (browse, search, preview Markdown, drag/upload/download local & `SSH` files) |
| `Ctrl+Shift+P` | Open **Command Palette** (`Up`/`Down` selects, `Enter` runs, `Escape` closes) |
| `Ctrl+Shift+F` | Search terminal output and scrollback (`Enter` / `Shift+Enter`, `Aa`, `.*`, `Escape`) |

### Clipboard, Appearance & Mouse

| Shortcut / Gesture | Action |
| --- | --- |
| `Ctrl+C` / `Ctrl+Shift+C` | Copy selected terminal text (`Ctrl+C` sends `SIGINT` when nothing is selected) |
| `Ctrl+V` / `Ctrl+Shift+V` | Paste text, clipboard images, or copied file paths |
| `Ctrl+Click` | Open URL or local `file:line` path under the cursor (auto-forwards remote `localhost:<port>` links on `SSH` tabs) |
| `Shift + Right-Click` | Pass right-click directly through to `tmux`, `vim`, and mouse-aware terminal apps |
| `Ctrl+Shift+L` | Switch live between **Dark Zinc** and **Light Zinc** themes |
| `Ctrl+,` | Open **Settings** dialog |

## Install a Package

Prebuilt `.deb`, `.rpm`, and portable Linux `.tar.gz` archives are attached to [GitHub Releases](https://github.com/akhtyamovpavel/AkhTerm/releases/latest) alongside `SHA256SUMS` and built continuously in GitHub Actions.

### Debian and Ubuntu (`.deb`)

Tested on Ubuntu 24.04 and 26.04 (`amd64`):

```sh
sudo apt install ./akhterm_2.3.2-1_amd64.deb
```

Launch **AkhTerm** from your application menu or run `akhterm` (`akhterm --version` prints version and build metadata). Remove with `sudo apt remove akhterm` (your configuration and saved state in `~` are preserved). See [.github/workflows/build-deb.yml](.github/workflows/build-deb.yml) and [.github/workflows/release.yml](.github/workflows/release.yml).

### Fedora (`.rpm`)

Tested on Fedora 41 and 42 (`x86_64`), including KDE Breeze GTK 3 and icon packages:

```sh
sudo dnf install ./akhterm-2.3.2-1.x86_64.rpm
```

Launch **AkhTerm** from your application menu or run `akhterm`. Remove with `sudo dnf remove akhterm`. See [.github/workflows/build-rpm.yml](.github/workflows/build-rpm.yml).

### Portable Linux Tarball (`.tar.gz`)

Extract `akhterm_2.3.2_linux_x86_64.tar.gz` to a user-writable directory (such as `~/.local/bin`) to run `akhterm` without root privileges and receive one-click atomic in-app self-updates.

AkhTerm runs natively under **Wayland** and **X11** on **GNOME** and **KDE Plasma** (`StartupWMClass=AkhTerm` in `org.akhterm.AkhTerm.desktop`).

## Quick Start

1. Click `+` in the tab strip or press `Ctrl+Shift+T` to open a local tab, then `cd` into a project directory.
2. Close AkhTerm and launch it again — your tab layout, working directories, and active focus are restored automatically.
3. If you have hosts in `~/.ssh/config`, open **Профили / SSH** and choose `ssh` for a remote shell or `tmux:main` for a persistent remote session (`Ctrl+Shift+R` reconnects).

## Build from Source

Install native GTK 3, VTE 2.91, and Fontconfig development packages plus Rust **1.85.1** (Cargo builds offline with zero external crates).

**Debian / Ubuntu:**

```sh
sudo apt install build-essential libfontconfig-dev libgtk-3-dev libvte-2.91-0
```

**Fedora:**

```sh
sudo dnf install gcc fontconfig-devel gtk3-devel vte291-devel
```

**Build & run:**

```sh
cargo build --release --offline --locked
./target/release/akhterm
```

Optional runtime tools: `ssh` (remote tabs), `tmux` on remote hosts, `htop` (monitor profile), `notify-send` (desktop notifications), and `wl-clipboard` (Wayland clipboard helpers).

**Build native installers locally:**

```sh
# Debian / Ubuntu (.deb -> target/deb/)
sudo apt install dpkg-dev
./packaging/build-deb.sh

# Fedora (.rpm -> target/rpm/)
sudo dnf install rpm-build
./packaging/build-rpm.sh

# Portable Linux tarball (.tar.gz -> target/tarball/)
./packaging/build-tarball.sh
```

**Run the test suite:**

```sh
cargo test --offline --locked
```

## Local Configuration

With a fresh profile, AkhTerm opens a single local shell in `~`. SSH polling and startup sessions are opt-in.

```sh
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/akhterm"
mkdir -p "$config_dir"
cp -n /usr/share/doc/akhterm/config.example.conf "$config_dir/config.conf"
```

When building from source, copy [config.example.conf](config.example.conf) instead. Override the config path with `AKHTERM_CONFIG`. Paths may be absolute, `~`, or `~/...`; fields are separated by `|` and `#` starts a comment.

| Setting | Purpose |
| --- | --- |
| `local \| key \| title \| icon \| directory` | Adds a named local shell profile to the menu |
| `monitor \| key \| title \| icon \| directory` | Adds an `htop` system monitor profile |
| `new-tab \| key` | Selects the profile opened by `Ctrl+Shift+T` |
| `startup \| key` | Opens a local profile on first launch (repeat to set order) |
| `startup-ssh \| host \| session` | Opens a remote `tmux` session on first launch (omit `session` for plain `SSH`) |
| `watch \| host` | Enables background `tmux` and GPU polling for an SSH host |
| `shell \| /path/to/shell` | Overrides `$SHELL` for local tabs |
| `theme \| dark` | Sets initial Zinc theme (`dark` or `light`) before manual toggle |
| `locale \| auto` | Sets UI language (`auto`, `ru`, or `en`) |
| `font \| JetBrains Mono 11` | Sets terminal Pango font (`<family> <size>`) |
| `scrollback \| 10000` | Sets scrollback line limit (`100`–`100000`) |
| `osc52 \| on` | Enables or disables `OSC 52` clipboard write relay (`on` or `off`) |
| `ssh-mux \| off` | Enables or disables the OpenSSH `ControlMaster` multiplexing pool (`on` or `off`, off by default) |
| `ssh-mux-host \| host` | Enables the OpenSSH `ControlMaster` multiplexing pool only for the given SSH host alias (useful for 2FA/password hosts) |
| `notify-secs \| 15` | Minimum command/turn duration in seconds before sending desktop notifications |
| `briefs \| directory` | Adds a Markdown briefs folder to Handoff and Task Dispatch |
| `mi-root \| directory` | Sets fallback project directory for Maintainability Index (`MI`) |

Runtime state (`tabs-v2` layout, `theme-v1` selection, and SSH watch toggles) is saved atomically under `${XDG_STATE_HOME:-~/.local/state}/akhterm` and takes precedence over initial `startup` and `theme` entries in `config.conf`. Keep machine-specific hosts and paths out of version control; use [config.example.conf](config.example.conf) as a shareable template.

## License

AkhTerm is licensed under the [MIT License](LICENSE). Native `.deb` and `.rpm` packages include [third-party library notices](packaging/NOTICE).

The interface bundles [Geist 1.7.0](https://github.com/vercel/geist-font/releases/tag/1.7.0) under the [SIL Open Font License 1.1](assets/fonts/OFL-Geist.txt).
