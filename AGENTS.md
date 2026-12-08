# AGENTS.md

Kiri is a local-first Tauri v2 desktop capture workspace (`src/` React/TS frontend + `src-tauri/` Rust backend) for macOS, Windows, and Linux.

## Non-automatable constraints

- Screenshot completion stays clipboard-first and restores focus to the originating app; never open the library automatically after every capture.
- Keep Kiri local-first: never add silent uploads, analytics, accounts, periodic update timers, or automatic remote OCR retries/fallbacks. Remote OCR always requires explicit per-image user disclosure (origin, model, dimensions, byte size) and never exposes credentials to the WebView.
- Keep `AssetLibrary` compatible with existing user libraries, preserve recoverable Trash, never touch a user's real library during QA, and never add a runtime synthetic-capture mode to the shipping app.
- On macOS, verify permission-sensitive changes with `./scripts/install-app.sh` and a stable `KIRI_SIGNING_IDENTITY`; never use ad-hoc signing or `tccutil reset`. Xvfb/browser emulation does not establish native Wayland, Windows DPI, or macOS permission acceptance.
- Public release notes must be English first then Simplified Chinese (`## English` / `## 中文`).

## Verification

Run `./scripts/check.sh` (or `--quick frontend|rust|ci` during iteration).
