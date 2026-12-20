# SentinelPal

SentinelPal is a cross-platform Rust AI desktop companion for system administrators and technical support engineers.

This MVP workspace is an implementation scaffold: platform-specific capture and overlay code is isolated behind shared traits, and the default build is cross-platform by crate.

## Workspace

- `core-types`: shared DTOs
- `platform-api`: platform-neutral traits
- `platform-win`: Windows 11 implementation
- `platform-linux`: Linux implementation
- `vision-pipe`: image preparation and pre-API redaction
- `llm-client`: OpenAI-compatible API client
- `sysadmin-engine`: context classification and command safety
- `preflight`: bounded DNS/MX/TXT and certificate checks for incident context
- `incident-memory`: opt-in local SQLite incident and resolution history
- `orchestrator`: rolling capture hashes, command previews, and escalation notes
- `mcp-server`: official `rmcp` stdio MCP tools for desktop context and incident search
- `webhooks`: allowlisted HTTPS webhook delivery with HMAC signatures
- `overlay-app`: desktop overlay
- `sentinelctl`: local CLI trigger

Additional workspace utilities:

- `cargo run -p sentinelctl -- preflight "mail.example.com returned 421"`
- `cargo run -p sentinelctl -- digest`
- `cargo run -p sentinel-mcp-server`

The Windows platform module reads the foreground window title/rect and clipboard;
Linux performs best-effort X11 capture with `xdotool` and clipboard integration.
Wayland requires a desktop-specific portal implementation and is not falsely
reported as implemented. Command execution remains copy-only; mutating actions
need explicit confirmation in the application integration.

The `preflight` and `incident-memory` crates are reusable building blocks and are
not yet connected to the overlay event loop. Pre-flight checks are read-only,
limited to five extracted targets, and certificate/DNS failures are returned as
evidence rather than inferred diagnoses. Incident history is stored under the
platform local application-data directory in `sentinel-pal/history.db`.

## Build

Install Rust, then run:

```sh
cargo check --workspace
cargo run -p sentinelctl -- dump-context
```

Platform implementations are intentionally stubs until OS integrations are wired.

## Phase 4 overlay

Run the MVP overlay scaffold with:

```sh
cargo run -p sentinel-overlay-app
```

The overlay demonstrates the transparent companion surface, speech bubble, action pills,
clipboard copy feedback, pin/close controls, follow-up input, and companion states.
Platform-specific per-region click-through and exact focus-window gaze anchoring remain
platform integration work.

On Windows, the overlay follows foreground-window changes by repositioning beside
the active window. Its companion state cycles between watching and speaking instead
of remaining permanently idle; if the bubble closes or collapses, it reopens after
a short inactive period.

## User interaction

The undecorated window exposes a drag title bar, minimize and close controls.
Users can type basic instructions in the follow-up field, including `help`,
`minimize`, `restore`, `move left/right/top/bottom/center`, `pin`, and `unpin`.
On Windows, the Mic button uses the local Windows Speech Recognition engine when
available, and responses can be spoken through Windows Speech Synthesis.

## First-run walkthrough

SentinelPal shows a five-step tutorial on first launch. Completion or skip is
stored in the user-local application data directory, so subsequent launches do
not repeat the walkthrough. Delete
`%LOCALAPPDATA%\SentinelPal\tutorial.complete` to show it again.

## Phase 5 hardening and packaging

Sensitive-window blocking is available from `sentinel-sysadmin-engine`
(`is_blocked_window_title`) and returns `"Paused (Sensitive Window)"` guidance.
Capture configuration defaults to `persist_screenshots = false`; capture frames
should remain in RAM and be discarded after the request completes.

Packaging assets are under [packaging](packaging):

- Ubuntu desktop entry and user systemd unit
- `cargo-deb` package metadata
- `cargo-wix` Windows MSI configuration and instructions

The Windows tray menu scaffold creates Watch Now, Pause Privacy, Switch API
Profile, and Quit entries. Their application actions are not yet wired to the
overlay event loop.
