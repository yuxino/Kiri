# Contributing to kiri

Thanks for helping make kiri better. Pull requests are welcome for bug fixes,
features, documentation, and translations, including your first contribution.

AI-assisted contributions are welcome. You may use AI tools to help with code,
tests, documentation, or translations. Please review and understand everything
you submit, verify it with checks appropriate to the change, and include a
summary of the change and your verification results in the PR.

CI runs required checks on ordinary commits; request platform acceptance packages
or full verification explicitly. See the [CI profiles and provenance boundaries](docs/qa/ci-tiers.md).

## Development setup

Use Rust 1.88+, Node.js 20.19+ (or 22.12+), and pnpm. macOS development
requires macOS 14+; Windows-specific behavior is also built in CI.

Install Xcode Command Line Tools on macOS, MSVC C++ build tools on Windows,
or the [Ubuntu dependencies](docs/linux.md#build-from-source) on Linux.

```bash
git clone https://github.com/yuxino/kiri.git
cd kiri
pnpm install --frozen-lockfile
pnpm tauri dev
# Compile the application without packaging an installer:
pnpm tauri build --no-bundle
```

macOS development requires a stable signing identity; see the
[signing guide](docs/adr/0008-stable-development-signing-identity.md).
Use the Tauri commands: a plain `cargo build` executable does not include
frontend assets.

Desktop builds fetch the pinned Newbee OCR CLI for their target and the shared
PP-OCRv6 small models. Build tooling verifies the files before packaging them.
Recognition works offline after installation.

Before submitting changes:

```bash
pnpm install --frozen-lockfile
pnpm test:release-tools
pnpm build
cargo test --locked --manifest-path src-tauri/Cargo.toml --all-targets
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
git diff --check
```

`src-tauri` is the only Rust workspace. Do not add a parallel root Cargo
workspace or a second Tauri application. Capture tests must use injected data
or an isolated harness; normal development and production builds always capture
the real desktop and use the real local library.

For macOS capture, recording, focus, or permission work, package with a stable
signing identity through `./scripts/package-app.sh`. Do not reset privacy
permissions or use the user's capture library as test data.

## Pull requests

- Keep each change focused and explain the user-facing behavior.
- Add or update core tests when changing storage, metadata, or geometry.
- Keep feature claims aligned with current source, `AGENTS.md`, accepted ADRs,
  and `docs/architecture.md`.
- Preserve local-first behavior. Network features require an explicit user
  action and a documented privacy model.
- Remove unused dependencies and avoid adding new ones without a concrete
  platform or product need.

Use Issues for bugs and feature discussion. Do not include private captures,
credentials, or personal paths in reports.
