#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

mode="all"
if [[ "${1:-}" == "--quick" ]]; then
  mode="${2:-frontend}"
elif [[ "${1:-}" != "" ]]; then
  echo "Usage: $0 [--quick frontend|rust|ci]" >&2
  exit 2
fi

run_frontend() {
  echo "==> [frontend] pnpm build"
  pnpm build
  echo "==> [frontend] pnpm test:release-tools"
  pnpm test:release-tools
}

run_ci_scripts() {
  echo "==> [ci] python QA unit tests"
  PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s scripts/qa -p 'test_*.py'
  PYTHONDONTWRITEBYTECODE=1 python3 scripts/qa/test_image_crop_pointer.py
  if [[ -f scripts/ci/check-repo-invariants.py ]]; then
    echo "==> [ci] repository invariants"
    PYTHONDONTWRITEBYTECODE=1 python3 scripts/ci/check-repo-invariants.py
  fi
  if [[ -f scripts/ci/check-repo-invariants-test.py ]]; then
    PYTHONDONTWRITEBYTECODE=1 python3 scripts/ci/check-repo-invariants-test.py
  fi
}

run_rust() {
  echo "==> [rust] cargo check"
  cargo check --manifest-path src-tauri/Cargo.toml
  echo "==> [rust] cargo test"
  cargo test --manifest-path src-tauri/Cargo.toml
}

case "$mode" in
  frontend)
    run_frontend
    ;;
  ci)
    run_ci_scripts
    ;;
  rust)
    run_rust
    ;;
  all)
    run_frontend
    run_ci_scripts
    run_rust
    echo "==> [git] git diff --check"
    git diff --check
    ;;
  *)
    echo "Unknown --quick target: $mode (expected: frontend, rust, ci)" >&2
    exit 2
    ;;
esac
