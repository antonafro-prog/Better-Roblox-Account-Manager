# Mastermind: consolidated spec

Source: `Obsidian Folder/Info Dump/Projects/Better Roblox Account Manager/The Idea.md`.

That note holds **four drafts of the same build prompt**, each repeating the
previous one and adding to it. The fourth draft stops partway through item 12.
This file merges them into one list, with the later drafts winning where they
disagree, and records what was built.

| Draft | What it added |
|---|---|
| 1 | Base app: vault, sign-in capture, TOTP, mutex launcher, FFlags, queue and governor, watchdog, server browser, Follow Main, proxies, profiles, cron, analytics, CLI/API, dashboard. Offered Tauri or Avalonia. |
| 2 | Settled on Tauri v2. Split into `ram-core`, `ram-daemon`, `ram-cli` and `src-tauri` with ts-rs bindings. Added `.ramshare`, the zero-credential launch pass, the Ultra-Potato asset swap, the CSRF pool, the proxy kill-switch, regex log triggers, humanized anti-AFK, the VIP parser and shift rotation. |
| 3 | Windows Home RDP wrapper (termsrv.dll patching), hidden-desktop fallback, portable mode, Roblox auto-download bootstrapper. |
| 4 (cut off) | GPU background throttling, ban-wave circuit breaker, multibox input broadcaster, two-way Discord bot. |

Status: **Built** (in this repo and tested), **Later** (in scope but not built
yet), **Won't build** (the reason is given).

## Architecture

| Item | Status | Notes |
|---|---|---|
| Tauri v2 + React 19 + TypeScript + Tailwind | Built | Tailwind 4, Vite 8. |
| `ram-core` shared library | Built | 115 unit tests. |
| `ram-daemon` separate background process | Built | Keeps running when the UI closes or crashes. One instance per data folder (file lock). |
| `ram-cli` | Built | status, accounts, launch, kill, follow, validate, totp, servers, fflags, retile, clean-cache, events, shutdown. |
| Typed IPC with ts-rs bindings | Built | `cargo test -p ram-core` regenerates `src/bindings/*.ts`. |
| Named pipe / Unix socket transport | Changed | Uses a loopback-only HTTP API instead, with a 256-bit bearer token and a Host-header check against DNS rebinding. The UI proxies every call through Rust, so the token never reaches the web view. |

## A. Security, 2FA and account hygiene

| Item | Status | Notes |
|---|---|---|
| OS-protected secret storage | Built | A random 256-bit master key lives in Windows Credential Manager (or Keychain / Secret Service). Cookies, TOTP seeds and the webhook URL sit in `secrets.bin`, sealed with AES-256-GCM. Nothing is stored in plain JSON. Storing only the key avoids Credential Manager's 2.5 KB limit, which long cookies exceed. |
| `.ramvault` fleet backup | Built | Argon2id (64 MiB, t=3) with AES-256-GCM. The header is bound as AAD, KDF parameters from the file are bounds-checked, and memory is zeroized. |
| `.ramshare` single-account export | Built | Same crypto, with an optional expiry that's enforced on import. |
| Isolated sign-in window with cookie capture | Built | An InPrivate WebView2 window captures `.ROBLOSECURITY` when sign-in finishes. It has no IPC permissions. |
| RFC 6238 TOTP and autofill | Built | Tested against the RFC 4226/6238 vectors. Accepts `otpauth://` links. Fills the 2-step code in the re-sign-in window. |
| Validate sessions, singly or in bulk | Built | `/v1/users/authenticated`, plus a periodic background check. |
| Refresh expiring cookies | Built differently | "Sign in again" re-captures a fresh session. New sessions are not minted from auth tickets (see Won't build). |
| Moderation watcher | Built | `usermoderation/v1/not-approved`. Banned or warned accounts are flagged and pulled out of the launch and rejoin queues. Error 268 also flags. |
| Discord webhook alerts | Built | Disconnects, rejoin loops, moderation, expired sessions, Robux drops and log triggers. 60 s per-topic cooldown with global spacing. |
| Bulk privacy sync | Later | Roblox's privacy endpoints need checking against a live account first. |
| Zero-credential launch pass (LAN/Tailscale ticket broker) | Later | |
| Ban-wave circuit breaker | Later | |

## B. Launcher and client optimization

| Item | Status | Notes |
|---|---|---|
| Multi-instance with no injection | Built (reworked after testing on Roblox 0.749) | Roblox 0.749 has two single-instance checks. **Startup handoff:** a new client looks up a mutex named after its own exe path, then passes its launch to the running client and exits. Beaten by launching each client from its own folder, `<data>/slots/NN`, which mirrors the version folder with hard links and junctions. Top-level folders such as `content` must be real folders: Roblox refuses to start when `content` is a junction. **Close-old-clients watcher:** every running client polls `ROBLOX_singletonMutex` and closes itself when it can take it after a new client starts. Beaten by the service owning that mutex on a dedicated thread, taking it over if another program releases it. `ROBLOX_singletonEvent` plays no part any more. |
| Hidden-desktop isolation (`CreateDesktopW`) | Built | Optional. Each group gets its own hidden desktop (`Mastermind-<group>`). **View** switches to it and shows an always-on-top Back window. Esc, Ctrl+Shift+M or a timer (default 2 min) switches back. Windows are tiled per desktop. Only works together with the slot launches above. Hidden clients still render, so use a low preset. Per-process `LOCALAPPDATA` redirection is not built. |
| Dynamic `RobloxPlayerBeta.exe` resolution | Built | Roblox, Bloxstrap and Fishstrap version folders, the protocol handler, or a custom path. Newest wins. |
| Direct launch with an auth ticket | Built | Passes the website's `roblox-player:` URI (which carries the ticket) to the exe, rather than `--app -t`. |
| Cache cleaner and protocol repair | Built | Deletes only inside known Roblox cache folders, never follows junctions, and skips files in use. Repair writes HKCU only. |
| FFlag manager with presets and FPS cap | Built | Uses flags on Roblox's allowlist only. Each launch slot gets its own `ClientAppSettings.json`, so an account can opt out and launch with normal graphics (checked against the client's `LoadClientSettingsFromLocal` log line). Roblox's own install gets the flags only if the user turns that on. Leaves flags it didn't write alone. |
| Tray-process cleanup | Built | A client that closes on its own starts `RobloxPlayerBeta.exe --launch-to-tray`. With several clients allowed these pile up (~150 MB each) and can hold the single-instance lock. Mastermind closes the ones its clients leave, excludes them from client counts, and offers a button when one blocks extra clients. |
| Ultra-Potato asset swap (replace content textures/sky/sounds) | Later | An "Ultra potato" FFlag preset exists. Swapping files inside Roblox's install is not built yet. |
| Staggered queue with jitter and CSRF pre-warm | Built | Waits 3–8 s between launches by default. Backs off on HTTP 429. |
| RAM governor and lower priority | Built | Pauses the queue above the threshold. Sets `BELOW_NORMAL_PRIORITY_CLASS`. |
| Log watchdog with regex triggers | Built | Pairs each client with its log file and tails it. Parses join, joined and disconnect codes. User regex triggers can alert, rejoin or stop. |
| Auto-rejoin with backoff and server hop | Built | Per-code policy: stop codes, flag codes, and a cap on rejoins in a row. |
| Portable mode | Built | `portable.flag` next to the exe keeps data in `./data`, with the master key wrapped by DPAPI. |
| Anti-AFK | Later | |
| Roblox auto-download bootstrapper | Later | |
| GPU background throttling | Later | |

## C. Fleet and automation

| Item | Status | Notes |
|---|---|---|
| Server browser | Built | Ordered emptiest or fullest first, filtered by free slots. Shows ping and FPS. Joins the picked accounts into a server. |
| VIP, share and deep-link parsing | Built | Place IDs, game URLs, `privateServerLinkCode`, `share?code=…&type=Server` (resolved through the API), `roblox://`, and "placeId jobId". |
| Follow an account | Built | The leader's own session reads its presence, so the JobId is always visible. |
| Multi-monitor window tiling | Built | |
| Cron scheduler | Built | Launch or stop a group, stop everything, check sessions, refresh Robux. Runs while the UI is closed. |
| Robux tracking, diffs and uptime/disconnect analytics | Built | |
| Local REST API and CLI | Built | |
| Per-account proxies | Later | |
| Launch profiles | Built | A profile sets graphics preset, FPS cap, hidden desktop and memory trimming. Groups get a default profile; an account can pick its own. Accounts without one use the global settings. Window size and launch targets are still global. |
| Memory trimming for background clients | Built | `SetProcessWorkingSetSizeEx(-1, -1)` 45 s after joining, then every 5 min, never on the foreground window. Measured on 0.749: a hidden client at 1,691 MB settled at 400–470 MB after a trim and kept running (`examples/trim_check.rs`). |
| Shift-rotation scheduler (N slots across a larger pool) | Later | |
| Inventory, RAP and group funds tracking | Later | |
| Multibox input broadcaster, two-way Discord bot | Later | |

## Won't build

| Item | Why |
|---|---|
| RDP Wrapper (patching `termsrv.dll`) | It modifies a protected Windows system file to unlock concurrent RDP sessions that Windows Home isn't licensed for. It also breaks on Windows updates. Hidden desktops (above) cover the isolation goal without it. |
| Telemetry and device-ID isolation (`AnalysticsSettings.xml`) and the proxy "leak kill-switch" | Their stated purpose is to stop Roblox from linking accounts to each other, which means evading Roblox's ban enforcement. |
| Input "humanization" to look non-automated | It exists to get past anti-cheat and bot detection. |
| Minting new cookies from auth tickets ("cookie refresher") | This is the technique stolen-cookie tools use. "Sign in again" covers the legitimate need. |

Running many accounts or automating play may break Roblox's Terms of Use. That
risk sits with whoever runs the tool.
