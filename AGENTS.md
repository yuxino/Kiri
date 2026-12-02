# Kiri repository guide for agents

This file is the first source of truth for agents working in this repository.
Read it before editing, then read `docs/architecture.md`.

## Start here

1. Run `git status -sb` before making changes.
2. Read `README.md`, `docs/roadmap.md`, and `docs/architecture.md`.
3. For capture-selection behavior, also read
   `docs/adr/0003-manual-region-selection.md`.
4. Treat every pre-existing modification and untracked file as user-owned.
   Never reset, discard, overwrite, or reformat unrelated work.
5. Completed implementation plans and the former Swift migration specs live in
   Git history, not the working tree. Do not reconstruct an old parallel
   project from them; current source, tests, this file, and accepted ADRs win.

## Product contract

Kiri is a local-first capture utility for macOS, Windows, and
Linux. Preserve these decisions:

- The default global capture shortcut is `⇧⌘A` on macOS and `Shift+Ctrl+A` on
  Windows and Linux X11. These use native global-hotkey registration; the shortcut does
  not require Input Monitoring permission. Settings accepts native-library-supported
  keys with optional modifiers and can restore this default. Bare typing/navigation
  keys and Shift-only choices need explicit confirmation; function/media keys or
  combinations containing Control, Alt, or Meta save directly (ADR 0111).
  On Wayland, the user configures `kiri --capture` in desktop settings, or opts
  in to GlobalShortcuts Portal setup where the actual interface is available.
  Preserve command guidance and truthful session/binding state (ADR 0075). Never
  install compositor bindings or FIFOs automatically (ADR 0051).
- The initial overlay offers Screenshot, Record, and OCR. The screenshot toolbar
  and saved-image editor offer Recognize QR Codes. QR recognition
  stays local; multiple codes keep their clickable image positions. Copy, open,
  and save are explicit actions after viewing content (ADR 0061).
- Window hover shows exactly one restrained monochrome outline without handles,
  dimensions, or stacked borders. Screenshot mode also offers a monochrome
  pixel/color loupe on idle hover (ADR 0082); dragging and annotation hide it.
  A click selects that
  window; a drag creates a custom region. Both selections remain movable and
  resizable with eight handles. Linux X11 supplies window bounds; Wayland uses
  region drag and currently rejects multiple connected displays before capture.
- Screenshot completion is clipboard-first and returns focus to the original
  application. Do not open the Kiri library after every capture.
- Escape cancels capture and countdown; Return confirms a screenshot.
- Annotation tools appear immediately after region selection. Existing text
  and shapes remain selectable and editable; size controls update live.
- Text backgrounds default to transparent. Mosaic is a continuous brush with
  adjustable diameter and intensity.
- Recording is Retina/DPI-scale, high-quality MP4. Kiri's recording controls
  and paused time must not appear in the exported video.
  Linux MP4 recording can include system audio and microphone through the local
  PulseAudio/PipeWire audio service. The timer and outline appear only outside the
  encoded region, where capture cannot include them. An outline edge that cannot
  stay a thin stroke is omitted instead of being drawn into the recording. A
  full-display selection keeps the tray recording icon and menu status, and a
  shell notification when that banner is outside the selection. Linux tray hover
  text stays the application name. Tray actions and `kiri --toggle-recording-pause` /
  `kiri --stop-recording` remain available. ScreenCast
  consent must select the same display as the frozen screenshot.
- The optional high-contrast red click ripple is visible live and is also captured.
- The 3-2-1 countdown is centered and compact; it must not dim the selected
  recording region.
- User-facing UI supports 18 languages: English, Simplified Chinese,
  Traditional Chinese, Japanese, German, Korean, French, Russian, Spanish,
  Portuguese (Brazil), Italian, Thai, Vietnamese, Indonesian, Turkish, Polish,
  Dutch, and Ukrainian. It follows the OS preferred language until the user
  chooses a language in Settings; that choice persists and applies to every open
  window.
- Captures stay local. Never add uploads, analytics, accounts, or network
  behavior without an explicit product decision and privacy documentation.
  Recording, merging, thumbnails, and GIF conversion use platform media APIs
  and must not download or launch a third-party media executable. On Linux that
  means system GStreamer plugins, not a downloaded FFmpeg binary.
- macOS and installed Windows application updates are signed. Opening the main
  panel checks for a newer version, with cached results and no periodic timer.
  Download, install, and macOS relaunch remain separate user actions; Windows explicitly offers Install
  and Restart, then exits into its passive NSIS installer and reopens afterward.
  GitHub Releases is an error-recovery link, not the normal updater.
  Linux uses replacement `.deb` packages downloaded and installed by the user;
  it does not expose the signed in-app updater. Ubuntu 24.04 / GNOME is the
  initial Linux target, with X11 compatibility. Do not claim AppImage delivery.
- All desktop platforms use the bundled PP-OCRv6 small model for local OCR.
  Linux keeps system Tesseract with `eng`, `chi_sim`, and `jpn` data for recovery.
  Linux videos support playback, GIF conversion, normal-speed cuts/reordering and
  MP4 export with source audio. Independently gated speed, effects, masks,
  annotations and stickers remain unavailable; never silently drop saved content.

## Repository map

- `src/` — React frontend: capture overlay, annotation canvas, library,
  editor, countdown/control/ripple windows, i18n (18 languages: en/zh-Hans/zh-Hant/ja/de/ko/fr/ru/es/pt-BR/it/th/vi/id/tr/pl/nl/uk), design tokens.
- `src-tauri/src/core/` — platform-independent models: geometry, recording
  policy, shortcut model, asset library (byte-compatible with the Swift
  version's `library.json`).
- `src-tauri/src/capture/` — per-platform capture backends (macOS:
  ScreenCaptureKit via objc2; Windows: xcap WGC + windows-capture + cpal;
  Linux: X11 `xcap`, Wayland `grim` or xdg-desktop-portal Screenshot;
  ScreenCast + PipeWire for recording).
- `src-tauri/src/platform/` — per-platform helpers: global shortcut, focus
  restoration, file reveal, click monitoring, capture exclusion.
- `src-tauri/src/record.rs` — platform-native encoding coordination (H.264 +
  AAC → MP4); macOS bridging lives in `src-tauri/src/macos_media.{rs,m}`;
  Linux bridging lives in `src-tauri/src/linux_media.rs`.
- `src-tauri/src/commands.rs` — the AppModel-equivalent command surface.
- `src-tauri/src/{ocr,gif,thumbnail,protocol,state}.rs` — OCR, GIF export,
  thumbnails, `kiri://` protocol, shared state.
- `scripts/` — packaging, stable development signing, and app-icon validation.
- `docs/architecture.md` — current runtime structure and platform boundaries.
- `docs/README.md` — index of current documentation and accepted decisions.
- `docs/readme/` — translated product overviews.
- `docs/privacy/` — English and Simplified Chinese privacy policies.
- `docs/roadmap.md` — completed capabilities and remaining validation.
- `docs/adr/` — accepted architecture/product decisions.

## Architecture boundaries

- `AppState` (state.rs) coordinates capture, library operations, recording
  state, and transient feedback. Synchronous Tauri commands run on the main
  thread (mirroring the Swift @MainActor design); heavy work spawns
  background threads.
- `capture::macos` runs the SCK stream on a dedicated thread; control flows
  through channels. `SCShareableContent` is main-thread-only — resolve it on
  the main thread.
- The recording pipeline is: platform capture (BGRA frames + PCM audio) →
  AVFoundation on macOS or Media Foundation on Windows → H.264/AAC MP4.
  Linux uses portal ScreenCast/PipeWire and system GStreamer for H.264 MP4,
  with optional PulseAudio monitor/input capture mixed into AAC on the same clock.
  macOS pause/resume segments are merged with AVFoundation.
- `AssetLibrary` is the persistence boundary. It shares the Swift version's
  storage layout (`~/Library/Application Support/kiri` on macOS,
  `%APPDATA%\kiri` on Windows, `$XDG_DATA_HOME/kiri` or `~/.local/share/kiri` on
  Linux) so existing libraries keep working. Preserve
  recoverable Trash and never manipulate a user's library directly during QA.
- Frontend windows render by `?window=` query param; the frozen capture is
  served through the `kiri://` protocol from memory.

## Required verification

For code, build or dependency changes, run the smallest relevant check while
editing, then all of the following before handoff. Documentation-only or
agent-instruction changes need exact diff, relevant link and formatting checks
(`git diff --check`); do not compile, package or install solely for those changes.

```bash
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
pnpm build
git diff --check
```

`src-tauri/target` is disposable build cache, not application or user data.
Keep the current usable build and dependencies with a concrete next use, not
all historical variants by default. At task completion, inspect old binaries,
object files and incremental state; remove superseded variants only after
checking current build references, running tasks and file use. File age alone
does not prove a dependency is unused. Build caches can speed later builds,
not the installed app's runtime; performance claims need comparable timing.

Reuse canonical output directories for each necessary platform, architecture
and profile. Avoid per-task copies of full checkouts, dependencies and targets
unless isolation is required. After verification, remove task-owned temporary
environments, obsolete installers and duplicate build/test bundles. Preserve
source, dirty work, credentials, capture libraries, signing identities and
necessary evidence. Distinguish project caches from shared runtimes; never
remove another project's active Cargo registry or toolchain during cleanup.
Git history and recovery snapshots are not disposable build cache.

Cross-target release builds still use `src-tauri/target/release` for host build
scripts and procedural macros. A current Universal or architecture-specific
output does not make that host profile obsolete; check those dependencies
before removing a whole profile.

Balanced Rust cache policy:

- Keep incremental compilation for daily development and focused tests. For
  complete acceptance and CI, scope `CARGO_INCREMENTAL=0` to the command or job;
  never disable it globally. In PowerShell, save the process environment value
  and restore it in `finally` (remove it afterward if originally unset).
- Reuse fixed outputs for each needed platform, architecture and profile, and
  the existing `CARGO_HOME`. Do not introduce a global shared `target-dir` or
  create full caches per task. Avoid repeatedly changing debug levels or
  `RUSTFLAGS`, which creates distinct build variants. Preserve an existing
  `line-tables-only` setting; where absent, measure the debugging/build trade-off
  separately before changing profiles. Do not promise unmeasured space savings.
- Preview exact cleanup paths and sizes, confirm no active build or file use,
  and acquire the relevant Cargo/rustc locks before deleting proven obsolete
  artifacts. File age alone is insufficient. Never strip crate-id hashes and
  keep only the newest same-name directory: different hashes can represent
  current profiles, features or targets. Within one complete crate-id directory,
  older completed incremental sessions may be removed after lock validation,
  retaining its latest completed session; skip active, unknown or ambiguous state.
- Cargo's automatic cache cleanup concerns Cargo home downloads, not project
  `target` outputs. Preserve reusable dependencies, shared toolchains, source,
  dirty work, credentials, user data, installed apps/signing identities and
  necessary validation evidence. Do not routinely clear an entire active target.
- Keep the host release dependencies described above, OCR runtime/model caches,
  and necessary `target/qa` evidence. The native shortcut harness already reuses
  `src-tauri/target`; independent QA manifests must follow the same policy.

Do not add a runtime synthetic-capture mode to the user-facing application.
Capture QA must use unit-level injected data or an isolated test harness, never
replace the visible desktop with a mock screen inside normal dev or prod Kiri.

For changes to capture, recording, permissions, focus, keyboard handling, or
overlay windows, also package and test the fixed-path app:

```bash
./scripts/install-app.sh
open /Applications/Kiri.app
```

Use a stable signing identity (`KIRI_SIGNING_IDENTITY`). Do not silently use
ad-hoc signing because it changes the privacy identity and can invalidate
Screen Recording/Input Monitoring permissions. Windows builds are verified
through GitHub Actions (`.github/workflows/build.yml`).

Linux changes also require the Ubuntu job's `.deb` build/install and isolated
X11 desktop check (`bash scripts/qa/linux-native.sh /usr/bin/kiri`). Its
temporary HOME/XDG directories contain only test assets. The Xvfb result does
not establish GNOME Wayland portal, hardware, or mixed-scale acceptance; use
the separate checklist in `docs/linux.md` and report those limits explicitly.

## UI acceptance checklist

- Verify Screenshot, Record, and OCR from the initial overlay, and QR recognition
  from the screenshot toolbar and saved-image editor.
- Verify the single-outline window hover and click selection, plus manual
  region drag, move, and all eight resize handles.
- Verify Escape and Return behavior and original-app focus restoration.
- Verify the toolbar at narrow regions and near every display edge.
- For settings layout changes, render the owning component with real styles at
  narrow/default/wide content widths, including long localized labels, long key
  combinations, and editing/error states. Check actual element geometry and
  overflow, and compare row positions and scroll offset before, during, and after
  editing so routine mode changes do not make the page jump. Review actual-scale
  visual hierarchy, density, alignment, and action clarity separately; geometry
  and interaction passes do not establish aesthetic acceptance. Browser platform
  emulation does not establish native Windows/Linux DPI, focus, or global-shortcut
  acceptance.
- For shortcut recording, verify native/browser input parity, pending-key
  confirmation, Escape/Tab navigation, IME/repeat/modifier guards, and cancellation
  or failed registration preserving the previous binding (ADR 0111).
- Verify text creation, IME input, second edit, live font sizing, and
  background styles.
- Verify mosaic brush diameter/intensity and editing of existing annotations.
- For recording, inspect extracted frames around start, click ripple,
  pause/resume, and stop. Confirm clarity and absence of all Kiri controls.
- Avoid leaving QA captures in the user's library. Move only agent-created
  test assets to Kiri Trash, which is recoverable; never empty Trash without
  consent.

## Localization and documentation

- All user-facing strings go through `t()`/`fmt()` in `src/i18n`; the English
  string is the key (matching the Swift L10n behavior).
- Keep all eighteen UI dictionaries identical in key set and formatting placeholders.
- Keep `README.md` and `docs/readme/*.md` concise product overviews: a short
  introduction, core features, a brief quick start, documentation links, and thanks.
  Integrate new capabilities into existing short bullets only when they change
  the overview. Do not append release-by-release or feature-by-feature interaction
  paragraphs. Put detailed controls, edge cases, and troubleshooting in the
  relevant `docs/usage.*.md` or focused guide instead.
- When the overview changes, update `README.md` and `docs/readme/zh-CN.md`
  together and keep all eight language overviews equivalent. Minor interaction
  changes belong in the guides and do not require additions to the README.
- Record durable interaction changes as a new ADR instead of rewriting old
  history without explanation.

## Git and release safety

- Current work may be intentionally dirty. Do not create a new branch, commit,
  merge, push, tag, or publish a release unless the user asks.
- When asked to commit, inspect the exact diff and keep unrelated user work
  out of the commit when possible.
- After an authorized merge, remove the completed task's local and remote
  branch only after checking the latest main, PR state and worktree use.
  Preserve main, protected branches, unmerged unique commits and active
  worktrees. Use Git to prune registrations only when their paths are verified
  absent; never remove another checkout's source to make a branch deletable.
- Do not delete capture data, reset privacy permissions, or replace signing
  identities as a troubleshooting shortcut.
- Never include private captures, credentials, personal absolute paths, or the
  contents of `~/Library/Application Support/kiri/` in commits.

## Release language

- Write public release notes in English first, followed by Simplified Chinese, using `## English` and `## 中文` sections. Translate the same changes, installation/update requirements, and verification limits; keep links, filenames, version numbers, and checksums exact.
- Keep release titles concise: product and version, with any descriptive subtitle in English and Chinese. Do not publish Chinese-only or English-only release descriptions.
- Use the same reviewed bilingual notes for GitHub Releases and updater metadata. Check generated release text before publishing; autogenerated commit lists alone are not bilingual release notes.
- Credit contributors for work first shipped in that release with plain `@username` mentions, then verify GitHub's native Contributors avatars on the public release page. Do not repeat historical credit on later releases merely because they bundle the same existing work.
