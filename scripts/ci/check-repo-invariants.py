#!/usr/bin/env python3
"""Executable repository invariants codified from Kiri's agent prose rules."""
from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path

EXPECTED_LANGUAGES = [
    "en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru",
    "es", "pt-BR", "it", "th", "vi", "id", "tr", "pl", "nl", "uk", "ar",
]
EXPECTED_USER_DOC_LOCALES = ["", ".zh-CN", ".zh-TW", ".ja", ".de", ".ko", ".fr", ".ru", ".ar"]
EXPECTED_README_FILES = [
    "README.md",
    "docs/readme/en.md",
    "docs/readme/zh-CN.md",
    "docs/readme/zh-TW.md",
    "docs/readme/ja.md",
    "docs/readme/de.md",
    "docs/readme/ko.md",
    "docs/readme/fr.md",
    "docs/readme/ru.md",
    "docs/readme/ar.md",
]

# Enforced after blinded ablation established the lean Condition C root instruction budget.
MAX_AGENTS_MD_BYTES = 4096
FORBIDDEN_PROSE_PATHS = (
    "docs/plans",
    "docs/spec",
    "docs/adr",
    "docs/qa",
    "docs/architecture.md",
    "docs/roadmap.md",
    "docs/windows-capture-incident.md",
)

FRONTEND_NET_RE = re.compile(r"\bWebSocket\s*\(|XMLHttpRequest|navigator\.sendBeacon|\bEventSource\s*\(")
FRONTEND_FETCH_RE = re.compile(r"\bfetch\s*\(")
FRONTEND_LOCAL_FETCH_ALLOWLIST = {
    "src/windows/EditorWindow.tsx",
    "src/windows/OverlayWindow.tsx",
}
EXTERNAL_FETCH_LITERAL_RE = re.compile(r"""\bfetch\s*\(\s*["'`]https?://""", re.IGNORECASE)
FORBIDDEN_MEDIA_BIN_RE = re.compile(r"""["'](?:ffmpeg|ffprobe|yt-dlp)(?:\.exe)?["']""")
FORBIDDEN_TCC_RE = re.compile(r"\btccutil\s+reset\b")
SECRET_OR_PATH_RE = re.compile(
    r"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----"
    r"|/Users/[A-Za-z0-9._-]+/"
    r"|C:\\\\Users\\\\[A-Za-z0-9._-]+\\\\"
)
STATIC_LOCALE_IMPORT_RE = re.compile(r"""^\s*import\s+\w+\s+from\s+["']\.\/(?!en\.json["'])[^"']+\.json["']""", re.MULTILINE)


def strip_rust_cfg_test(source: str) -> str:
    idx = source.find("#[cfg(test)]")
    return source if idx < 0 else source[:idx]


def check_version_parity(root: Path, errors: list[str]) -> None:
    pkg = json.loads((root / "package.json").read_text(encoding="utf-8"))
    tauri_conf = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    cargo_toml = (root / "src-tauri/Cargo.toml").read_text(encoding="utf-8")
    cargo_lock = (root / "src-tauri/Cargo.lock").read_text(encoding="utf-8")

    pkg_ver = pkg.get("version")
    tauri_ver = tauri_conf.get("version")
    m_toml = re.search(r'(?ms)^\[package\].*?^version\s*=\s*"([^"]+)"', cargo_toml)
    toml_ver = m_toml.group(1) if m_toml else None
    m_lock = re.search(r'(?ms)^\[\[package\]\]\s*\nname\s*=\s*"kiri"\s*\nversion\s*=\s*"([^"]+)"', cargo_lock)
    lock_ver = m_lock.group(1) if m_lock else None

    versions = {
        "package.json": pkg_ver,
        "src-tauri/tauri.conf.json": tauri_ver,
        "src-tauri/Cargo.toml": toml_ver,
        "src-tauri/Cargo.lock": lock_ver,
    }
    if len(set(versions.values())) != 1 or None in versions.values():
        errors.append(f"version mismatch across manifests: {versions}")


def check_i18n_invariants(root: Path, errors: list[str]) -> None:
    i18n_index = (root / "src/i18n/index.ts").read_text(encoding="utf-8")
    if STATIC_LOCALE_IMPORT_RE.search(i18n_index):
        errors.append(
            "src/i18n/index.ts must not statically import non-English locale JSON files "
            "(use lazy dynamic import() to keep window entry chunks compact)"
        )
    rust_locale = (root / "src-tauri/src/core/locale.rs").read_text(encoding="utf-8")
    m_rust = re.search(r"pub const LANGUAGES:\s*\[&str;\s*\d+\]\s*=\s*\[([\s\S]*?)\];", rust_locale)
    rust_langs = re.findall(r'"([^"]+)"', m_rust.group(1)) if m_rust else []
    if rust_langs != EXPECTED_LANGUAGES:
        errors.append(f"Rust LANGUAGES mismatch: {rust_langs}")

    compact_js = (root / "scripts/compact-translations.mjs").read_text(encoding="utf-8")
    compact_langs = re.findall(r'"([a-z]{2}(?:-[A-Za-z]+)?)"', compact_js)
    if compact_langs != EXPECTED_LANGUAGES:
        errors.append(f"scripts/compact-translations.mjs language list mismatch: {compact_langs}")

    json_langs = sorted(p.stem for p in (root / "src/i18n").glob("*.json"))
    if json_langs != sorted(EXPECTED_LANGUAGES):
        errors.append(f"src/i18n/*.json mismatch: {json_langs}")


def check_privacy_and_platform_boundaries(root: Path, errors: list[str]) -> None:
    # 0. Production CSP must never allow external network connections from WebViews.
    tauri_conf = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    csp = ((tauri_conf.get("app") or {}).get("security") or {}).get("csp") or ""
    m_connect = re.search(r"connect-src\s+([^;]+)", csp)
    if not m_connect:
        errors.append("src-tauri/tauri.conf.json: missing connect-src directive in production CSP")
    else:
        tokens = set(m_connect.group(1).split())
        allowed_tokens = {"'self'", "ipc:", "http://ipc.localhost", "kiri:", "http://kiri.localhost"}
        extra = sorted(tokens - allowed_tokens)
        if extra:
            errors.append(
                f"src-tauri/tauri.conf.json: production CSP connect-src allows external origins: {extra}"
            )

    # 1. Frontend must never make external network calls; only explicit local kiri:// loaders may call fetch().
    for path in sorted((root / "src").rglob("*")):
        if not path.is_file() or path.suffix not in (".ts", ".tsx", ".js", ".mjs"):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        rel = path.relative_to(root).as_posix()
        if FRONTEND_NET_RE.search(text) or EXTERNAL_FETCH_LITERAL_RE.search(text):
            errors.append(f"{rel}: direct frontend network API call violates Rust-only network boundary")
        elif FRONTEND_FETCH_RE.search(text) and rel not in FRONTEND_LOCAL_FETCH_ALLOWLIST:
            errors.append(f"{rel}: unexpected fetch() outside local kiri:// allowlist")
        if SECRET_OR_PATH_RE.search(text):
            errors.append(f"{rel}: contains personal absolute path or private key material")

    # 2. Rust production sources must not spawn third-party media binaries, reset TCC, or leak local paths.
    for path in sorted((root / "src-tauri/src").rglob("*")):
        if not path.is_file() or path.suffix not in (".rs", ".m", ".h"):
            continue
        if path.name.endswith("_tests.rs") or path.name == "tests.rs":
            continue
        raw = path.read_text(encoding="utf-8", errors="replace")
        prod = strip_rust_cfg_test(raw) if path.suffix == ".rs" else raw
        rel = path.relative_to(root).as_posix()
        if FORBIDDEN_MEDIA_BIN_RE.search(prod):
            errors.append(f"{rel}: references forbidden third-party media binary (must use native media APIs)")
        if FORBIDDEN_TCC_RE.search(prod):
            errors.append(f"{rel}: must never invoke `tccutil reset`")
        if SECRET_OR_PATH_RE.search(prod):
            errors.append(f"{rel}: contains personal absolute path or private key material")

    # 3. Repository scripts must never run `tccutil reset`.
    for path in sorted((root / "scripts").rglob("*")):
        if not path.is_file() or path.suffix not in (".sh", ".py", ".mjs", ".js", ".ps1"):
            continue
        if path.name == "check-repo-invariants.py" or path.name == "check-repo-invariants-test.py":
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        rel = path.relative_to(root).as_posix()
        if FORBIDDEN_TCC_RE.search(text):
            errors.append(f"{rel}: must never invoke `tccutil reset`")


def check_user_docs_and_links(root: Path, errors: list[str]) -> None:
    for rel in EXPECTED_README_FILES:
        if not (root / rel).is_file():
            errors.append(f"missing required user overview doc: {rel}")
    for stem in ("usage", "video-editing"):
        for suffix in EXPECTED_USER_DOC_LOCALES:
            rel = f"docs/{stem}{suffix}.md"
            if not (root / rel).is_file():
                errors.append(f"missing required user guide: {rel}")

    md_files = [
        p for p in root.glob("*.md") if p.is_file()
    ] + [
        p for p in (root / "docs").rglob("*.md") if p.is_file()
    ]
    link_re = re.compile(r"\[[^\]]*\]\(([^)]+)\)|\b(?:href|src)=[\"']([^\"']+)[\"']")
    for md in sorted(md_files):
        text = md.read_text(encoding="utf-8", errors="replace")
        for m in link_re.finditer(text):
            target = (m.group(1) or m.group(2) or "").strip()
            if not target:
                continue
            cleaned = target.lstrip("<").rstrip(">").split("?", 1)[0].split("#", 1)[0]
            if not cleaned or re.match(r"^(?:[a-z]+:|/)", cleaned, re.IGNORECASE):
                continue
            from urllib.parse import unquote
            resolved = (md.parent / unquote(cleaned)).resolve()
            if not resolved.exists():
                errors.append(f"broken relative link: {md.relative_to(root).as_posix()} -> {target}")


def check_agent_doc_budget(root: Path, errors: list[str], enforce_budget: bool) -> None:
    for forbidden in FORBIDDEN_PROSE_PATHS:
        if (root / forbidden).exists():
            errors.append(f"forbidden competing prose path exists: {forbidden}")
    if not enforce_budget:
        return
    agents_md = root / "AGENTS.md"
    if not agents_md.is_file():
        errors.append("AGENTS.md is missing")
        return
    size = agents_md.stat().st_size
    if size > MAX_AGENTS_MD_BYTES:
        errors.append(
            f"AGENTS.md is {size} bytes, exceeding the {MAX_AGENTS_MD_BYTES}-byte budget "
            "(turn enforceable constraints into code/lints/tests instead of prose)"
        )


def check_repo(root: Path, enforce_budget: bool = True) -> list[str]:
    errors: list[str] = []
    check_version_parity(root, errors)
    check_i18n_invariants(root, errors)
    check_privacy_and_platform_boundaries(root, errors)
    check_user_docs_and_links(root, errors)
    check_agent_doc_budget(root, errors, enforce_budget=enforce_budget)
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    parser.add_argument(
        "--skip-doc-budget",
        action="store_true",
        default=False,
    )
    args = parser.parse_args()
    errors = check_repo(args.root.resolve(), enforce_budget=not args.skip_doc_budget)
    if errors:
        for err in errors:
            print(f"INVARIANT VIOLATION: {err}", file=sys.stderr)
        return 1
    print("Repository invariants passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
