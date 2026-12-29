import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import test from "node:test";
import { Window } from "@tauri-apps/api/window";
import { fileURLToPath } from "node:url";

const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function filesUnder(directory, extensions) {
  if (!existsSync(directory)) return [];
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const candidate = join(directory, entry.name);
    if (entry.isDirectory()) return filesUnder(candidate, extensions);
    return entry.isFile() && extensions.some((extension) => entry.name.endsWith(extension))
      ? [candidate]
      : [];
  });
}

function releaseWindowsJob(source) {
  const workflow = source.replace(/\r\n?/g, "\n");
  return workflow.match(/\n  build-windows:\n([\s\S]*)$/)?.[1];
}

function assertReleaseNativeGates(source) {
  const job = releaseWindowsJob(source);
  assert.ok(job, "the Windows release job must exist");
  assert.match(job, /releaseDraft:\s*true/);
  const steps = job.split(/^      - /m).slice(1);
  const install = steps.findIndex(step => step.startsWith("name: Install and smoke-test both Windows packages\n"));
  const upload = steps.findIndex(step => step.startsWith("name: Upload portable package to draft release\n"));
  assert.ok(install >= 0 && upload > install, "native acceptance must precede portable publication");
  assert.match(steps[install], /"KIRI_QA_INSTALLED_EXE=\$env:KIRI_QA_INSTALLED_EXE" \| Out-File -FilePath \$env:GITHUB_ENV/,
    "later gates must inherit the executable installed from the release installer");
  for (const driver of ["countdown", "shortcut"]) {
    const index = steps.findIndex(step => step.includes(`run: python scripts/qa/${driver}-native.py\n`));
    assert.ok(index > install && index < upload, `${driver} must check the installed release before final upload`);
    assert.doesNotMatch(steps[index], /^\s*(?:if|continue-on-error):/m, `${driver} cannot be optional or ignore failures`);
    const timeout = Number(steps[index].match(/timeout-minutes:\s*(\d+)/)?.[1]);
    assert.ok(timeout >= 3 && timeout <= 8, `${driver} needs a bounded native-test timeout`);
    const artifact = steps.find(step => step.includes(`path: ${driver}-native-review/\n`));
    assert.ok(artifact, `${driver} must retain its evidence`);
    assert.match(artifact, /uses: actions\/upload-artifact@/);
    assert.match(artifact, /if: always\(\)/, `${driver} evidence must survive failure`);
  }
}

function markdownTargetPath(destination) {
  // Strip URL components before decoding; encoded ? and # can be filename text.
  return destination.replace(/^<|>$/g, "").split(/[?#]/, 1)[0];
}

test("the repository has one canonical Tauri and Cargo project", () => {
  for (const obsoletePath of ["Cargo.toml", "Cargo.lock", "crates", "tauri-app"]) {
    assert.equal(
      existsSync(join(repositoryRoot, obsoletePath)),
      false,
      `${obsoletePath} would shadow or duplicate the canonical src-tauri project`,
    );
  }
});

test("pinned screenshot windows get only their dedicated topmost permission", () => {
  const capability = JSON.parse(
    readFileSync(join(repositoryRoot, "src-tauri", "capabilities", "default.json"), "utf8"),
  );
  const pin = JSON.parse(
    readFileSync(join(repositoryRoot, "src-tauri", "capabilities", "pin.json"), "utf8"),
  );
  assert.equal(capability.windows.includes("pin-*"), true);
  assert.equal(capability.permissions.includes("core:window:allow-set-always-on-top"), false);
  assert.deepEqual(pin.windows, ["pin-*"]);
  assert.deepEqual(pin.permissions, ["core:window:allow-set-always-on-top"]);
});

test("image close completion adds destroy only to image-editor callers", () => {
  const directory = join(repositoryRoot, "src-tauri", "capabilities");
  const image = JSON.parse(readFileSync(join(directory, "image-close.json"), "utf8"));
  assert.deepEqual(image.windows, ["editor-*"]);
  assert.deepEqual(image.permissions, ["core:window:allow-destroy"]);
  const destroyCallers = readdirSync(directory).filter(name => name.endsWith(".json"))
    .flatMap(name => {
      const capability = JSON.parse(readFileSync(join(directory, name), "utf8"));
      return capability.permissions.includes("core:window:allow-destroy") ? capability.windows : [];
    });
  assert.deepEqual(destroyCallers.sort(), ["editor-*", "viewer-*"]);
});

test("installed Tauri close listener requires destroy only after the guard allows closure", async () => {
  const previousWindow = globalThis.window;
  const calls = [];
  let callback;
  globalThis.window = {
    __TAURI_INTERNALS__: {
      transformCallback: handler => { callback = handler; return 1; },
      invoke: async (command, args) => { calls.push({ command, args }); return 1; },
    },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
  };
  try {
    const editor = new Window("editor-public-fixture", { skip: true });
    let allowed = false;
    const stop = await editor.onCloseRequested(event => { if (!allowed) event.preventDefault(); });
    const event = { event: "tauri://close-requested", id: 1, payload: null };
    await callback(event);
    assert.equal(calls.some(call => call.command === "plugin:window|destroy"), false);
    allowed = true;
    await callback(event);
    assert.deepEqual(calls.filter(call => call.command === "plugin:window|destroy"), [
      { command: "plugin:window|destroy", args: { label: "editor-public-fixture" } },
    ]);
    await stop();
  } finally { globalThis.window = previousWindow; }
});

test("permission-sensitive macOS entry points never allow ad-hoc signing", () => {
  const paths = [
    ".github/workflows/build.yml",
    ".github/workflows/release.yml",
    "scripts/codesign-identity.sh",
    "scripts/install-app.sh",
    "scripts/kiri-macos-dev-runner",
    "scripts/package-app.sh",
    "scripts/package-macos-release.sh",
  ];
  for (const relativePath of paths) {
    const source = readFileSync(join(repositoryRoot, relativePath), "utf8");
    assert.equal(
      source.includes("KIRI_ALLOW_ADHOC_SIGNING"),
      false,
      `${relativePath} must not expose an ad-hoc permission-flow escape hatch`,
    );
    assert.equal(
      /APPLE_SIGNING_IDENTITY:\s*["']?-["']?/.test(source),
      false,
      `${relativePath} must not publish with an ad-hoc identity`,
    );
  }
});

test("macOS releases use one verified Universal DMG", () => {
  const source = readFileSync(
    join(repositoryRoot, "scripts", "package-macos-release.sh"),
    "utf8",
  );

  assert.match(source, /--target universal-apple-darwin --bundles app,dmg/);
  assert.match(source, /aarch64-apple-darwin/);
  assert.match(source, /x86_64-apple-darwin/);
  assert.match(source, /hdiutil verify/);
  assert.match(source, /lipo -archs/);
  assert.match(source, /codesign --verify --deep --strict/);
  assert.doesNotMatch(source, /--no-sign|KIRI_ALLOW_ADHOC_SIGNING/);
});

test("macOS exact-artifact acceptance can install a verified prebuilt app", () => {
  const source = readFileSync(join(repositoryRoot, "scripts", "install-app.sh"), "utf8");
  assert.match(source, /KIRI_BUILD_APP/);
  assert.match(source, /using prebuilt package for exact-artifact acceptance/);
  assert.match(source, /verify_kiri_app "\$BUILD_APP"/);
  assert.doesNotMatch(source, /KIRI_ALLOW_ADHOC_SIGNING|--no-sign/);
});

test("release CI does not create an intentional red light or ad-hoc macOS package", () => {
  const workflow = readFileSync(
    join(repositoryRoot, ".github", "workflows", "release.yml"),
    "utf8",
  ).replace(/\r\n?/g, "\n");
  const windowsJob = releaseWindowsJob(workflow);

  assert.doesNotMatch(workflow, /\bexit\s+1\b/, "policy must not deliberately fail a release");
  assert.doesNotMatch(workflow, /\n  build-macos:/);
  assert.doesNotMatch(workflow, /runs-on:\s*macos-|--bundles\s+(?:app|dmg)|package-app\.sh/);

  assert.ok(windowsJob, "release.yml must retain the Windows release job");
  assert.match(windowsJob, /needs: verify-version/);
  assert.match(windowsJob, /releaseDraft:\s*true/);
});

test("release Windows job parsing accepts LF and CRLF", () => {
  const fixture = [
    "jobs:",
    "  verify-version:",
    "    runs-on: ubuntu-latest",
    "  build-windows:",
    "    needs: verify-version",
    "    releaseDraft: true",
  ].join("\n");

  for (const newline of ["\n", "\r\n"]) {
    const windowsJob = releaseWindowsJob(fixture.replaceAll("\n", newline));
    assert.match(windowsJob, /needs: verify-version/);
    assert.match(windowsJob, /releaseDraft:\s*true/);
  }
});

test("release native gates validate the actual installed bundle and keep failure evidence", () => {
  const workflow = readFileSync(join(repositoryRoot, ".github/workflows/release.yml"), "utf8");
  for (const newline of ["\n", "\r\n"]) {
    assertReleaseNativeGates(workflow.replace(/\r?\n/g, newline));
  }
  const shortcut = readFileSync(join(repositoryRoot, "scripts/qa/shortcut-native.py"), "utf8");
  assert.match(shortcut, /installed_exe = os\.environ\.get\("KIRI_QA_INSTALLED_EXE"\)/);
  assert.match(shortcut, /executable = Path\(installed_exe or "src-tauri\/target\/release\/kiri\.exe"\)\.resolve\(\)/);
  assert.match(shortcut, /"source": "installed" if installed_exe else "compiled fallback"/);
  assert.match(shortcut, /report\["candidate"\]\["sha256"\] = hashlib\.sha256\(executable\.read_bytes\(\)\)\.hexdigest\(\)/);
  assert.match(shortcut, /subprocess\.Popen\(\[str\(executable\)\]/);
});

test("release gate regression rejects missing, optional and failure-ignoring native checks", () => {
  const workflow = readFileSync(join(repositoryRoot, ".github/workflows/release.yml"), "utf8");
  for (const driver of ["countdown", "shortcut"]) {
    const command = `run: python scripts/qa/${driver}-native.py`;
    for (const replacement of ["run: echo skipped", `if: false\n        ${command}`, `continue-on-error: true\n        ${command}`]) {
      assert.throws(() => assertReleaseNativeGates(workflow.replace(command, replacement)));
    }
    assert.throws(() => assertReleaseNativeGates(workflow.replace(`path: ${driver}-native-review/`, "path: unrelated/")));
  }
  assert.throws(() => assertReleaseNativeGates(workflow.replace("-FilePath $env:GITHUB_ENV", "-FilePath other-file")));
});

test("completed migration material stays in Git history", () => {
  for (const obsoletePath of ["docs/plans", "docs/spec"]) {
    assert.equal(
      existsSync(join(repositoryRoot, obsoletePath)),
      false,
      `${obsoletePath} must not act as a competing source of truth`,
    );
  }
});

test("Markdown link paths ignore queries and anchors but preserve encoded filename characters", () => {
  for (const suffix of ["", "?v=abcdef", "#demo", "?raw=true#demo", "#demo?example"]) {
    assert.equal(markdownTargetPath(`docs/demos/preview.gif${suffix}`), "docs/demos/preview.gif");
  }
  assert.equal(markdownTargetPath("<docs/demo%20image.png?v=abc>"), "docs/demo%20image.png");
  assert.equal(markdownTargetPath("docs/question%3Fmark%23.md?raw=true"), "docs/question%3Fmark%23.md");
  assert.equal(markdownTargetPath("#features"), "");
  assert.equal(markdownTargetPath("?raw=true"), "");
  assert.equal(markdownTargetPath("missing-file.md?v=abc"), "missing-file.md");
  assert.equal(existsSync(resolve(repositoryRoot, markdownTargetPath("missing-file.md?v=abc"))), false);
});

test("current Markdown and HTML documentation links resolve inside the repository", () => {
  const topLevelMarkdown = readdirSync(repositoryRoot, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(".md"))
    .map((entry) => join(repositoryRoot, entry.name));
  const markdownFiles = [
    ...topLevelMarkdown,
    ...filesUnder(join(repositoryRoot, "docs"), [".md"]),
  ];
  const broken = [];
  for (const markdownPath of markdownFiles) {
    const markdown = readFileSync(markdownPath, "utf8");
    const destinations = [
      ...Array.from(markdown.matchAll(/\[[^\]]*\]\(([^)]+)\)/g), match => match[1]),
      ...Array.from(markdown.matchAll(/\b(?:href|src)=["']([^"']+)["']/g), match => match[1]),
    ];
    for (const target of destinations) {
      const destination = markdownTargetPath(target);
      if (!destination || /^(?:[a-z]+:|\/)/i.test(destination)) continue;
      const resolved = resolve(dirname(markdownPath), decodeURIComponent(destination));
      if (!existsSync(resolved)) {
        broken.push(`${relative(repositoryRoot, markdownPath)} -> ${destination}`);
      }
    }
  }
  assert.deepEqual(broken, []);
});

test("translation dictionaries stay aligned and contain no orphaned keys", () => {
  const languages = ["en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru",
    "es", "pt-BR", "it", "th", "vi", "id", "tr", "pl", "nl", "uk", "ar"];
  const dictionaries = languages.map((language) =>
    JSON.parse(readFileSync(join(repositoryRoot, "src", "i18n", `${language}.json`), "utf8")),
  );
  const englishKeys = Object.keys(dictionaries[0]);
  for (let index = 1; index < dictionaries.length; index += 1) {
    assert.deepEqual(Object.keys(dictionaries[index]), englishKeys, `${languages[index]} keys differ`);
  }

  const sourceFiles = [
    ...filesUnder(join(repositoryRoot, "src"), [".ts", ".tsx"]),
    ...filesUnder(join(repositoryRoot, "src-tauri", "src"), [".rs", ".m"]),
  ];
  const source = sourceFiles.map((path) => readFileSync(path, "utf8")).join("\n");
  const orphaned = englishKeys.filter((key) => !source.includes(key));
  assert.deepEqual(orphaned, [], `orphaned translation keys: ${orphaned.join(", ")}`);

  assert.ok(sourceFiles.every((path) => !relative(repositoryRoot, path).startsWith("..")));
});

test("CSS custom properties are defined once they are used and are not orphaned", () => {
  const cssFiles = filesUnder(join(repositoryRoot, "src"), [".css"]);
  const css = cssFiles.map((path) => readFileSync(path, "utf8")).join("\n");
  const declared = new Set(
    [...css.matchAll(/^\s*--([\w-]+)\s*:/gm)].map((match) => match[1]),
  );
  const used = new Set([...css.matchAll(/var\(--([\w-]+)/g)].map((match) => match[1]));
  assert.deepEqual([...used].filter((name) => !declared.has(name)), [], "undefined CSS variables");
  assert.deepEqual([...declared].filter((name) => !used.has(name)), [], "orphaned CSS variables");
});
