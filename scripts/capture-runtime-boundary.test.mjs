import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const rustRoot = join(repositoryRoot, "src-tauri", "src");
const removedFixtureSwitch = ["KIRI", "CAPTURE", "FIXTURE"].join("_");

function rustSources(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return rustSources(path);
    return entry.isFile() && entry.name.endsWith(".rs") ? [path] : [];
  });
}

test("the interactive runtime cannot replace the desktop with a capture fixture", () => {
  const offenders = rustSources(rustRoot)
    .filter((path) => readFileSync(path, "utf8").includes(removedFixtureSwitch))
    .map((path) => path.slice(repositoryRoot.length + 1));

  assert.deepEqual(offenders, []);
});

test("the click ripple stays passive so recording hotkeys keep focus", () => {
  const commands = readFileSync(join(rustRoot, "commands.rs"), "utf8");
  const rippleBuilder = commands.match(
    /fn create_ripple_window\([\s\S]*?(?=\nstruct StartedRecorder)/,
  )?.[0];

  assert.ok(rippleBuilder, "create_ripple_window must remain present");
  assert.match(rippleBuilder, /\.focused\(false\)/);
  assert.match(rippleBuilder, /set_window_click_through\(app, "ripple"\)/);
});

test("the keystroke overlay stays passive and is removed with its recording", () => {
  const commands = readFileSync(join(rustRoot, "commands.rs"), "utf8");
  const keysBuilder = commands.match(/fn create_keys_window\([\s\S]*?\r?\n}\r?\n/)?.[0];

  assert.ok(keysBuilder, "create_keys_window must remain present");
  assert.match(keysBuilder, /\.focused\(false\)/);
  assert.match(keysBuilder, /\.focusable\(false\)/);
  assert.match(keysBuilder, /set_window_click_through\(app, "keys"\)/);
  // Unlike the recording controls, the overlay is meant to be captured.
  assert.doesNotMatch(keysBuilder, /set_content_protected|set_window_capture_excluded/);

  // The monitor and its window only live for the recording that asked for them.
  assert.match(
    commands,
    /fn cleanup_abandoned_recording\([\s\S]*?stop_click_monitor\(app\);\s*stop_key_monitor\(app\);/,
    "a cancelled recording must remove the key monitor",
  );
  assert.match(
    commands,
    /stop_click_monitor\(&app\);\s*stop_key_monitor\(&app\);\s*close_recording_windows\(&app\);/,
    "a finished recording must remove the key monitor before closing its windows",
  );
  assert.match(commands, /\["countdown", "control-panel", "recording-region", "ripple", "keys"\]/);
  const capabilities = JSON.parse(
    readFileSync(join(repositoryRoot, "src-tauri", "capabilities", "default.json"), "utf8"),
  );
  assert.ok(capabilities.windows.includes("keys"), "the overlay window needs its event capability");
});

test("keystroke labels are never logged or persisted", () => {
  const app = readFileSync(join(rustRoot, "lib.rs"), "utf8");
  const monitor = app.match(/pub fn ensure_key_monitor\([\s\S]*?\r?\n}\r?\n/)?.[0];
  const formatter = readFileSync(join(rustRoot, "core", "key_combo.rs"), "utf8");

  assert.ok(monitor, "ensure_key_monitor must remain present");
  assert.match(monitor, /emit_to\("keys", "keys-press"/);
  assert.doesNotMatch(monitor, /\.emit\("keys-press"/);
  // Kiri's own pause/stop shortcuts must stay out of the exported video.
  assert.match(monitor, /is_recording_control_shortcut\(&handle, &stroke\)/);
  for (const source of [monitor, formatter]) {
    assert.doesNotMatch(source, /log::|println!|eprintln!|dbg!|append_error_log|save_preference/);
  }
});

for (const name of ["start_capture_with_mode", "linux_capture_commit"]) {
  test(`${name} rechecks scrolling capture while holding the shared transition lock`, () => {
    const commands = readFileSync(join(rustRoot, "commands.rs"), "utf8");
    const body = commands.match(new RegExp(`fn ${name}\\([\\s\\S]*?\\n\\}`))?.[0];
    assert.ok(body, `${name} must remain present`);
    const transition = body.indexOf("let _transition = state.library_transition.lock().unwrap();");
    assert.ok(transition >= 0, "capture publication must hold the shared transition lock");
    const locked = body.slice(transition);
    const guard = locked.indexOf("crate::scroll_capture::ensure_idle(");
    const capture = locked.indexOf("state.capture.lock()");
    assert.ok(guard >= 0 && guard < capture, "the early preflight check cannot substitute for a recheck before capture state is read");
    if (name === "linux_capture_commit") {
      assert.match(
        locked.slice(guard, capture),
        /restore_capture_origin\(app, &prep\.hidden_windows, prep\.was_kiri_frontmost, prep\.pid\);[\s\S]*return Err\(error\);/,
        "a rejected post-portal commit must restore its preflight window state",
      );
    }
  });
}

test("scrolling capture transfers ownership under the same transition lock", () => {
  const source = readFileSync(join(rustRoot, "scroll_capture.rs"), "utf8");
  const start = source.match(/fn start\(app: AppHandle,[\s\S]*?\n\}/)?.[0];
  assert.ok(start, "scrolling capture start must remain present");
  const transition = start.indexOf("let _transition = state.library_transition.lock().unwrap();");
  const active = start.indexOf("let mut active = state.scroll_capture.0.lock().unwrap();");
  const take = start.indexOf("flow.session.take()");
  const publish = start.indexOf("*active = Some(");
  assert.ok(transition >= 0 && transition < active && active < take && take < publish);
  assert.doesNotMatch(start.slice(transition, publish), /drop\(_transition\)/);
});

test("capture confirmation finalizes only after its owner IPC returns", () => {
  const commands = readFileSync(join(rustRoot, "commands.rs"), "utf8").replace(/\r\n?/g, "\n");
  const overlay = readFileSync(
    join(repositoryRoot, "src", "windows", "OverlayWindow.tsx"),
    "utf8",
  );

  const confirmation = commands.match(
    /fn confirm_capture_inner\([\s\S]*?(?=\npub\(crate\) fn finalize_confirmed_capture_after_overlay_destroyed)/,
  )?.[0];
  assert.ok(confirmation, "confirm_capture_inner must remain present");
  assert.doesNotMatch(
    confirmation,
    /defer_capture_overlay_close|window\.close\(\)|show_completion_preview/,
    "the synchronous backend callback must not destroy its owner or create feedback WebViews",
  );
  assert.match(
    commands,
    /pending_capture_completion[\s\S]*PendingCaptureCompletion/,
    "successful capture feedback must wait for overlay destruction",
  );
  assert.match(
    commands,
    /fn finalize_confirmed_capture_after_overlay_destroyed[\s\S]*show_completion_preview/,
    "completion preview creation must run from the overlay destruction path",
  );
  const confirmationAwait = overlay.indexOf("await api.confirmCapture");
  const ownerCloseAwait = overlay.indexOf(
    "await getCurrentWindow().close()",
    confirmationAwait,
  );
  assert.ok(confirmationAwait >= 0, "the overlay must await capture confirmation");
  assert.ok(
    ownerCloseAwait > confirmationAwait,
    "the overlay must wait for the confirmation response before closing itself",
  );
  assert.doesNotMatch(
    overlay.slice(confirmationAwait, ownerCloseAwait),
    /\bcatch\b|\bfinally\b/,
    "the successful confirmation path must close before leaving its try block",
  );
});

test("Windows resident WebViews are dispatched outside IPC and event callbacks", () => {
  const commands = readFileSync(join(rustRoot, "commands.rs"), "utf8");
  const state = readFileSync(join(rustRoot, "state.rs"), "utf8");
  const app = readFileSync(join(rustRoot, "lib.rs"), "utf8");
  const confirmation = commands.match(/pub async fn show_confirm_dialog\([\s\S]*?(?=\n#\[tauri::command\])/)[0];
  assert.match(confirmation, /#\[cfg\(windows\)\][\s\S]*window_tasks::dispatch/);
  assert.match(confirmation, /receiver\s*\.await/);
  assert.doesNotMatch(confirmation, /WebviewWindowBuilder/);
  for (const [source, name] of [[app, "show_library_window"], [state, "show_completion_toast"], [state, "show_completion_preview"]]) {
    const wrapper = source.slice(source.indexOf(`fn ${name}(`), source.indexOf(`fn ${name}_inner(`));
    assert.match(wrapper, /#\[cfg\(windows\)\][\s\S]*window_tasks::dispatch/, name);
    assert.doesNotMatch(wrapper, /WebviewWindowBuilder/, name);
  }
  for (const name of ["empty_trash", "permanently_delete", "batch_permanently_delete"]) {
    const wrapper = commands.slice(commands.indexOf(`pub async fn ${name}(`), commands.indexOf(`fn ${name}_inner(`));
    assert.match(wrapper, /spawn_blocking/, `${name} must not wait for thumbnail or disk work on the UI thread`);
  }
});
