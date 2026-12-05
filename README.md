# Mastermind

A desktop manager for running several Roblox accounts on one Windows PC. It replaces
the archived `ic3w0lf22/Roblox-Account-Manager` and keeps sessions encrypted,
launches clients side by side, rejoins after disconnects, and schedules work while
the window is closed.

What's built and what isn't is in [SPEC.md](SPEC.md), merged from the four drafts
in the Obsidian note.

## Run it

You need Rust (stable, MSVC toolchain), the Visual Studio C++ Build Tools, Node 20+,
and WebView2 (already on Windows 10/11).

```sh
npm install
npm run app          # builds the background service + CLI, then opens the app in dev mode
```

Build an installer that includes the service and CLI:

```sh
npm run build:release   # → target/release/bundle/nsis/Mastermind_0.1.0_x64-setup.exe
```

## How it fits together

```
 ┌──────────────┐   Tauri commands    ┌──────────────┐  loopback HTTP + bearer token  ┌──────────────┐
 │ React UI     │ ──────────────────► │ src-tauri    │ ─────────────────────────────► │ ram-daemon   │
 │ (web view)   │   (no token here)   │ (Rust host)  │                                │ queue, watch-│
 └──────────────┘                     └──────────────┘          ram-cli ────────────► │ dog, cron,   │
                                                                                      │ vault        │
                                                                                      └──────┬───────┘
                                                              spawns RobloxPlayerBeta.exe ◄──┘
```

| Path | What's in it |
|---|---|
| `crates/ram-core` | Crypto, vault, TOTP, Roblox API client, launch URIs, link parser, FFlags, log parser, process/window control, tiling, cron, webhooks. The IPC types live in `model.rs`. |
| `crates/ram-daemon` | The background service: launch queue and resource governor, log watchdog and auto-rejoin, validation/economy/scheduler loops, the REST API. |
| `crates/ram-cli` | `ram-cli status`, `ram-cli launch alt1 alt2 --link 920587237`, `ram-cli kill --group Farm`, … |
| `src-tauri` | Desktop host: starts the service, proxies API calls, runs the isolated Roblox sign-in window. |
| `src` | React dashboard. `src/bindings` is generated; don't edit it. |

Data lives in `%APPDATA%\Mastermind`, or in `.\data` beside the exe when a
`portable.flag` file sits next to it. Set `RAM_DATA_DIR` to point the service, CLI
and app somewhere else (handy for a test profile).

## Development

```sh
cargo test --workspace     # Rust tests; also regenerates src/bindings/*.ts
npm run typecheck          # TypeScript
```

The service writes a daily log to `<data dir>\logs\daemon.log`.

## Notes

- **Multiple clients.** Each client starts from its own folder under
  `<data dir>\slots`, which mirrors the Roblox install with hard links and
  junctions. The service also owns `ROBLOX_singletonMutex` so running clients
  don't close when a new one starts. If something else holds that
  mutex (a Roblox window opened from the website, or another account
  manager), the app says which is likely and asks you to close it.
- **Hidden desktops.** Optional (Performance page). Each group's clients run on an
  invisible desktop. Use View (or `ram-cli view <group>`) to look, and press Esc
  to come back. It also returns on its own after a couple of minutes.
- **Sessions.** The cookie is captured from Mastermind's own InPrivate sign-in
  window. If a session expires, use "Sign in again"; the saved authenticator code
  fills in for you.
- **Launch profiles.** Graphics preset, FPS cap, hidden desktop and memory
  trimming per group or per account (Performance page, and an account's
  Details tab). Memory trimming asks Windows to take back pages a background
  client isn't using; the window you're using is never trimmed.
- **FFlags.** Only flags on Roblox's allowlist are used. Each launch slot has
  its own `ClientSettings\ClientAppSettings.json`, so every account can have
  its own flags. Roblox's own install
  only gets Mastermind's flags if "Also use for Roblox opened from the
  website" is on, and Mastermind never touches flags it didn't write there.
- **Roblox's tray app.** A client that closes on its own starts Roblox's tray
  process (`--launch-to-tray`). Mastermind closes the ones its own clients
  leave and doesn't count them as clients.
- Running several accounts or automating play may break Roblox's Terms of Use.

## Licence

MIT. See [LICENSE](LICENSE). Mastermind isn't made by or affiliated with Roblox.
