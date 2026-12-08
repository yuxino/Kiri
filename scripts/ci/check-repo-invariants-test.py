#!/usr/bin/env python3
"""Mutation tests proving every check in check-repo-invariants.py rejects violations."""
from __future__ import annotations

import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path

SCRIPT_PATH = Path(__file__).resolve().with_name("check-repo-invariants.py")
SPEC = importlib.util.spec_from_file_location("check_repo_invariants", SCRIPT_PATH)
MOD = importlib.util.module_from_spec(SPEC)
assert SPEC and SPEC.loader
SPEC.loader.exec_module(MOD)


def build_valid_repo(root: Path) -> None:
    (root / "package.json").write_text(json.dumps({"name": "kiri", "version": "1.7.1"}), encoding="utf-8")
    (root / "src-tauri").mkdir(parents=True)
    (root / "src-tauri/tauri.conf.json").write_text(
        json.dumps({
            "version": "1.7.1",
            "app": {"security": {"csp": "default-src 'self'; connect-src ipc: http://ipc.localhost kiri: http://kiri.localhost"}},
        }),
        encoding="utf-8",
    )
    (root / "src-tauri/Cargo.toml").write_text('[package]\nname = "kiri"\nversion = "1.7.1"\n', encoding="utf-8")
    (root / "src-tauri/Cargo.lock").write_text('[[package]]\nname = "kiri"\nversion = "1.7.1"\n', encoding="utf-8")

    (root / "src/i18n").mkdir(parents=True)
    (root / "src/i18n/index.ts").write_text('import en from "./en.json";\nexport const x = () => import("./fr.json");\n', encoding="utf-8")
    for lang in MOD.EXPECTED_LANGUAGES:
        (root / f"src/i18n/{lang}.json").write_text("{}", encoding="utf-8")

    (root / "src-tauri/src/core").mkdir(parents=True)
    langs_rs = ", ".join(f'"{l}"' for l in MOD.EXPECTED_LANGUAGES)
    (root / "src-tauri/src/core/locale.rs").write_text(
        f"pub const LANGUAGES: [&str; {len(MOD.EXPECTED_LANGUAGES)}] = [{langs_rs}];\n",
        encoding="utf-8",
    )
    (root / "scripts").mkdir(parents=True)
    (root / "scripts/compact-translations.mjs").write_text(f"const langs = [{langs_rs}];\n", encoding="utf-8")

    (root / "docs/readme").mkdir(parents=True)
    for rel in MOD.EXPECTED_README_FILES:
        (root / rel).write_text("# Kiri\n", encoding="utf-8")
    for stem in ("usage", "video-editing"):
        for suffix in MOD.EXPECTED_USER_DOC_LOCALES:
            (root / f"docs/{stem}{suffix}.md").write_text("# Guide\n", encoding="utf-8")
    (root / "AGENTS.md").write_text("# AGENTS.md\nMinimal.\n", encoding="utf-8")


class RepoInvariantsMutationTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="kiri-inv-test-"))
        build_valid_repo(self.tmp)

    def tearDown(self) -> None:
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_valid_fixture_passes(self) -> None:
        self.assertEqual(MOD.check_repo(self.tmp, enforce_budget=True), [])

    def test_rejects_version_drift(self) -> None:
        conf = json.loads((self.tmp / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        conf["version"] = "1.7.2"
        (self.tmp / "src-tauri/tauri.conf.json").write_text(json.dumps(conf), encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("version mismatch" in e for e in errors), errors)

    def test_rejects_permissive_csp_connect_src(self) -> None:
        conf = json.loads((self.tmp / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        conf["app"]["security"]["csp"] = "default-src 'self'; connect-src https://evil.example"
        (self.tmp / "src-tauri/tauri.conf.json").write_text(json.dumps(conf), encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("connect-src allows external origins" in e for e in errors), errors)

    def test_rejects_static_non_english_locale_import(self) -> None:
        (self.tmp / "src/i18n/index.ts").write_text(
            'import en from "./en.json";\nimport fr from "./fr.json";\n', encoding="utf-8"
        )
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("statically import non-English" in e for e in errors), errors)

    def test_rejects_frontend_direct_network_call(self) -> None:
        (self.tmp / "src/leak.ts").write_text('export const x = () => fetch("https://example.com");\n', encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("network API call" in e for e in errors), errors)

    def test_rejects_third_party_media_binary_in_rust(self) -> None:
        (self.tmp / "src-tauri/src/bad.rs").write_text('fn run() { let _ = "ffmpeg"; }\n', encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("third-party media binary" in e for e in errors), errors)

    def test_rejects_tccutil_reset_and_personal_paths(self) -> None:
        (self.tmp / "scripts/bad.sh").write_text("tccutil reset ScreenCapture\n", encoding="utf-8")
        (self.tmp / "src/path.ts").write_text('export const p = "/Users/alice/secret";\n', encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("tccutil reset" in e for e in errors), errors)
        self.assertTrue(any("personal absolute path" in e for e in errors), errors)

    def test_rejects_broken_doc_links(self) -> None:
        (self.tmp / "README.md").write_text("[broken](docs/does-not-exist.md)\n", encoding="utf-8")
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("broken relative link" in e for e in errors), errors)

    def test_rejects_oversized_agents_md_when_budget_enabled(self) -> None:
        (self.tmp / "AGENTS.md").write_text("x" * (MOD.MAX_AGENTS_MD_BYTES + 1), encoding="utf-8")
        self.assertEqual(MOD.check_repo(self.tmp, enforce_budget=False), [])
        errors = MOD.check_repo(self.tmp)
        self.assertTrue(any("exceeding the" in e for e in errors), errors)

    def test_rejects_pruned_agent_prose_reintroduction(self) -> None:
        for rel in ("docs/adr/0001-test.md", "docs/qa/note.md", "docs/architecture.md", "docs/roadmap.md"):
            target = self.tmp / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("# stale prose\n", encoding="utf-8")
            errors = MOD.check_repo(self.tmp)
            self.assertTrue(any("forbidden competing prose path" in e for e in errors), (rel, errors))
            if target.parent != self.tmp / "docs":
                shutil.rmtree(target.parent)
            else:
                target.unlink()


if __name__ == "__main__":
    unittest.main()
