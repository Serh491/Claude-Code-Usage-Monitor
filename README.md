# Claude Code Usage Monitor

![Windows](https://img.shields.io/badge/platform-Windows-blue)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

A lightweight, open-source Windows taskbar widget for monitoring Claude Code usage limits and reset times. It can also display usage for Codex, Google Antigravity, OpenCode Go, Cursor, Grok Build, GitHub Copilot, and Mistral Vibe.

See the [user guide](USER_GUIDE.md) for theme customisation and everyday settings,
or the [changelog](CHANGELOG.md) for version history and notable changes.

![Claude Code Usage Monitor running in the Windows taskbar](.github/animation.gif)

## Features

- Displays current usage and time remaining until each limit resets
- Counts usage up from zero or down from the full allowance, whichever you prefer
- Supports Claude Code, Codex, Google Antigravity, OpenCode Go, Cursor, Grok Build, GitHub Copilot, and Mistral Vibe
- Supports multiple accounts for Claude Code and Codex
- Lives in the Windows taskbar with quick controls in the system tray
- Supports multiple monitors and Windows startup
- Includes configurable refresh intervals, providers, languages, and updates
- Provides built-in themes and a visual Theme Studio for custom layouts
- Collects no analytics or telemetry

## Requirements

- Windows 10 or Windows 11
- At least one supported provider installed and signed in

Claude Code credentials can be detected from the CLI, Claude desktop app, or WSL. Other providers are optional and can be enabled independently from the dashboard.

## Installation

Install the latest release with WinGet:

```powershell
winget install CodeZeno.ClaudeCodeUsageMonitor
```

Alternatively, download `claude-code-usage-monitor.exe` from [GitHub Releases](https://github.com/CodeZeno/Claude-Code-Usage-Monitor/releases).

Chocolatey packaging is prepared for publication to the community repository;
availability depends on its first submission being approved. See
[Chocolatey installation and release notes](docs/chocolatey.md) for commands,
upgrade behavior, and publication details.

See [updater verification](docs/updater.md) for the portable updater's integrity checks and trust boundary.

## Usage

Start the monitor:

```powershell
claude-code-usage-monitor
```

Open the settings dashboard directly:

```powershell
claude-code-usage-monitor --dashboard
```

Use the dashboard to select providers, change the refresh interval, choose a display, enable startup, or customize the widget. **Settings > Display > Usage direction** switches the default theme and other themes that support this setting between showing what has been used and what is left, with Used as the default. Selecting Remaining makes a fresh limit read 100% and drain as you work.

Theme authors can opt in with `.display` bindings, including `{claude.session.display:usage_line}` and `{claude.session.display:usage_badge}`. Existing `.percentage`, `.remaining`, and unsuffixed usage summaries keep their meaning; warning thresholds should continue to use `.percentage`.

In the default theme, left-click a provider tray icon to show or hide the widget and right-click it to open the menu.

## Provider setup

| Provider | Setup |
| --- | --- |
| Claude Code | Sign in with the Claude Code CLI or desktop app. Windows and WSL credentials are detected automatically. |
| Codex | Install and sign in to the Codex CLI, then enable Codex in **Providers**. |
| Google Antigravity | Sign in to Antigravity, then enable it in **Providers**. |
| OpenCode Go | Connect an OpenCode Go account, configure the credentials described below, then enable OpenCode in **Providers**. |
| Cursor | Sign in to Cursor, then enable it in **Providers**. The local session is detected automatically. |
| Grok Build | Run `grok login` in the Grok Build CLI, then enable Grok in **Providers**. The signed-in session is detected automatically. |
| GitHub Copilot | Sign in with the Copilot CLI (`copilot`, then `/login`) or the GitHub CLI (`gh auth login`), then enable Copilot in **Providers**. The stored login is detected automatically. |
| Mistral Vibe | Run `vibe` and sign in when it asks, then enable Mistral in **Providers**. The stored key is detected automatically. |

For OpenCode Go, set `OPENCODE_GO_WORKSPACE_ID` and `OPENCODE_GO_AUTH_COOKIE`, or create `%APPDATA%\opencode-go\config.json`:

```json
{
  "workspaceId": "wrk_01...",
  "authCookie": "__Host-console_session=your-session-cookie-value"
}
```

The workspace ID is part of the OpenCode Go console URL: `https://opencode.ai/console/<workspaceId>/go`. Copy the `__Host-console_session` cookie from an authenticated `opencode.ai` browser session, including its name as shown above. A full Cookie header containing `__Host-console_session` or the legacy `auth` cookie is also accepted unchanged; no empty `auth=;` prefix is needed. A bare `st_` session value without the cookie name is sent as `__Host-console_session`, and other bare values as the legacy `auth` cookie. If OpenCode Go still asks you to sign in, the `--diagnose` log names the cookies that were sent; an old sealed `Fe26.2**` value no longer works, so copy the current `__Host-console_session` cookie again. These formats work for both `authCookie` and `OPENCODE_GO_AUTH_COOKIE`. Set `OPENCODE_GO_CONFIG_FILE` to use a different config path. The monitor reads usage from the console JSON API using this workspace ID and cookie.

For Cursor, `CURSOR_SESSION_TOKEN` can override the automatically detected local session.

Grok Build usage comes from the session the CLI stores in `%USERPROFILE%\.grok\auth.json`, read through the same billing endpoint as the CLI's own `/usage` panel. Set `GROK_HOME` if the CLI keeps its home directory elsewhere. Only xAI sign-in entries are used; corporate identity-provider tokens and stored API keys are excluded. A bare `XAI_API_KEY` is not enough: the shared weekly allowance is only readable with a signed-in session. Grok reports one pool per billing period rather than a five-hour window, so the monitor shows it on the long-window row alongside the other providers, leaving the short-window row empty. On-demand spending replaces the pool on that row once any is used, as it already does for Claude Code and Codex.

GitHub Copilot usage comes from `api.github.com/copilot_internal/user`, the endpoint Copilot's own editors and CLI read. The monitor uses the first GitHub login that endpoint accepts, in this order: the `COPILOT_GITHUB_TOKEN`, `GH_TOKEN`, or `GITHUB_TOKEN` environment variable, the Copilot CLI login, then the GitHub CLI login, both read from Windows Credential Manager. Copilot spends one premium-request pool per calendar month, so the monitor shows it on the long-window row and leaves the short-window row empty. Metered chat and completion allowances, as on Copilot Free, are available to themes through `copilot.limits.chat` and `copilot.limits.completions`.

Mistral Vibe usage comes from `api.mistral.ai/v1/billing/budget`, the endpoint the Vibe CLI reads for its own usage display. The monitor uses the first key that endpoint accepts, in this order: the `MISTRAL_API_KEY` environment variable, the `.env` file Vibe writes in `%USERPROFILE%\.vibe` (or `VIBE_HOME`), then the key Vibe stores in Windows Credential Manager. The Vibe allowance is one pool per billing month, so the monitor shows it on the long-window row and leaves the short-window row empty. If the key's workspace role cannot read billing, Mistral refuses the request and the monitor shows that error; `--diagnose` logs which key was tried.

## Data and privacy

The monitor reads local sign-in credentials for enabled providers and sends usage requests directly to their official services. It has no backend service, collects no telemetry, and does not upload credentials or project files.

Credentials are read without modifying the provider files that contain them. When Grok Build rejects a stored token, the monitor asks the Grok CLI to refresh its own session rather than rewriting `auth.json` itself. OpenCode Go credentials saved in a JSON configuration file are plain text and should be protected like a browser session cookie.

## Troubleshooting

Hover over the tray icon for the latest failure reason, or check the account
status under **Settings > Providers > Accounts**. Missing credentials, expired
or rejected logins, network failures, HTTP errors, and unexpected usage responses
have distinct messages. Sign in again using the Claude desktop app or the CLI
that owns the affected account, then refresh the monitor.

Open **Diagnostics** in the dashboard and enable recording to inspect or copy
polling errors. Logging is optional; enable it before reproducing the problem.

Run diagnostics with:

```powershell
claude-code-usage-monitor --diagnose
```

The diagnostic log is written to `%TEMP%\claude-code-usage-monitor.log`. Application settings are stored in `%APPDATA%\ClaudeCodeUsageMonitor\settings.json`.

If the app unexpectedly closes because of a Rust panic, it automatically appends
the panic message, source location, and thread details to the same log, even when
diagnostic recording is off. Copy the log before starting a new `--diagnose`
session, which clears it. Review and redact credentials, account identifiers,
and personal information before sharing relevant excerpts in a crash report.
Report suspected vulnerabilities privately using [SECURITY.md](SECURITY.md).

## Build from source

Install [Rust via rustup](https://www.rust-lang.org/tools/install), then run:

```powershell
cargo build --release
```

The repository pins Rust 1.95.0 in `rust-toolchain.toml`; rustup automatically
selects this version. CI uses the same version. When upgrading Rust, update
`rust-toolchain.toml`, `.github/workflows/release.yml`, and the `rust-version`
in `Cargo.toml` together.

The executable will be created at `target\release\claude-code-usage-monitor.exe`.

Windows MSVC builds statically link the C runtime through `.cargo/config.toml`,
including release builds in CI. The executable does not require a separate
Microsoft Visual C++ Redistributable installation; it still uses built-in Windows
system libraries.

See [dependency security](docs/dependency-security.md) for automated dependency
updates, CI security checks, and the commands to run those checks locally.

## Contributing and community

See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup, reporting bugs,
and submitting pull requests, and follow our [Code of Conduct](CODE_OF_CONDUCT.md).
For suspected vulnerabilities or credential exposure, use the private reporting
instructions in our [security policy](SECURITY.md).

## Deploying on another Windows PC

- **Prerequisites:** Windows 10/11 and Claude Desktop installed from the MSIX package (`Claude_pzs8sxrjxfjjc!Claude`).
- **Get the binary and launchers:** Download the `release-exe` artifact from GitHub Actions (or build `cargo build --release --locked` on a machine with Rust) and place `claude-code-usage-monitor.exe` next to the repository root or inside `scripts/` alongside `Launch-ClaudeWithMonitor.ps1`, `Launch-ClaudeWithMonitor.vbs`, and `Install-DesktopShortcut.ps1`.
- **Create the Desktop shortcut:** Run:
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\Install-DesktopShortcut.ps1
  ```
  This creates `Claude + Monitor.lnk` on the Desktop pointing to `wscript.exe` and `scripts\Launch-ClaudeWithMonitor.vbs`.
- **Recommended `settings.json` options** (`%APPDATA%\ClaudeCodeUsageMonitor\settings.json`):
  - `claude_visibility_mode`: `"window_open"` (default), `"foreground"`, or `"always"`.
  - `exit_with_claude`: `true` (default) to close the monitor when all `claude.exe` processes exit.
  - `lock_taskbar`: `true` (recommended, or enable **Lock to taskbar** in the widget menu) so the Windows taskbar does not auto-eject the widget to floating mode when app buttons or the `ctx` block widen it.
- **Session context counter (`ctx`):** Reads only local Claude Code `.jsonl` logs under `%CLAUDE_CONFIG_DIR%\projects` or `%USERPROFILE%\.claude\projects` and hides automatically after 30 minutes without updates. Cloud Cowork sessions without a local VM do not write `.jsonl` transcripts to disk.

## Architecture and limitations

- **Claude Desktop lifecycle synchronization:** `scripts/Launch-ClaudeWithMonitor.ps1` (and the silent `scripts/Launch-ClaudeWithMonitor.vbs` wrapper) starts the Claude Desktop MSIX package (`explorer.exe shell:AppsFolder\Claude_pzs8sxrjxfjjc!Claude`) alongside `claude-code-usage-monitor.exe`. When `exit_with_claude` is `true` in `settings.json` (default), the monitor closes via `WM_CLOSE` once `claude.exe` has been seen running and remains absent for three consecutive 500 ms checks.
- **Window visibility and API poll pausing:** `claude_visibility_mode` in `settings.json` supports `window_open` (default: visible while an unminimized, uncloaked main Claude Desktop window exists), `foreground` (visible while Claude Desktop or the widget owns focus), and `always`. Surfaces hide via `SW_HIDE` and show via `SW_SHOWNA` without stealing keyboard focus; scheduled quota polls are deferred while hidden and resumed when the widget becomes visible again.
- **Session context token counter:** A background tracker reads the latest non-sidechain `usage` entry from the newest top-level `<project>/*.jsonl` log written by local Claude Code sessions under `%CLAUDE_CONFIG_DIR%\projects` or `%USERPROFILE%\.claude\projects` (ignoring `agent-*.jsonl` and `subagents/`) and exposes `input_tokens + cache_creation_input_tokens + cache_read_input_tokens` to themes as `claude.session.context_tokens`. Cloud Cowork sessions without a local VM do not write `.jsonl` transcripts to disk, and logs not updated for more than 30 minutes report `0` so stale counts hide automatically. The built-in `Classic v1` theme shows the counter when `claude.session.context_tokens > 0` and highlights thresholds at 30k (orange) and 40k (red).
- **Limitations:** Targets Windows 10/11 only. CI builds run `cargo build --release --locked` without modifying `Cargo.toml` or `Cargo.lock`, and outbound network requests stay restricted to `poller/` and `updater/`.

## License

Licensed under the [MIT License](LICENSE).
