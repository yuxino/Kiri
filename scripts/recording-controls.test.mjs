import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, deferred, nodes, settleRequests } from "./helpers/library-render-harness.mjs";

const read = name => readFileSync(new URL(`../src/windows/${name}`, import.meta.url), "utf8");
function controlsSource(layout, panel) {
  return 'import React from "react";\n' + layout
    .replace(/^import .* from "react";\r?\n/m, "")
    .replace(/^import .* from "..\/lib\/ipc";\r?\n/m, "") + panel
    .replace(/^import .* from "\.\/useRecordingControlsLayout";\r?\n/m, "");
}
const source = controlsSource(read("useRecordingControlsLayout.ts"), read("ControlPanelWindow.tsx"));
const recording = { isRecording: true, isPaused: false, isStarting: false,
  isTransitioning: false, isFinalizing: false, elapsedLabel: "02:17" };

function controls(options = {}) {
  const layouts = [], positions = [], timers = new Map();
  const size = { width: 247.2, height: 52 };
  const attributes = new Map(), styles = new Map();
  const element = {
    setAttribute: (name, value) => attributes.set(name, value),
    removeAttribute: name => attributes.delete(name),
    style: {
      setProperty: (name, value) => styles.set(name, value),
      removeProperty: name => styles.delete(name),
    },
    getBoundingClientRect() {
      let width = size.width;
      if (attributes.has("data-compact")) width = 184;
      if (attributes.has("data-narrow")) width = 146;
      if (attributes.has("data-minimal")) width = 96;
      const limit = parseFloat(styles.get("--kiri-record-controls-max-width"));
      return { width: Number.isFinite(limit) ? Math.min(width, limit) : width, height: size.height };
    },
  };
  let sequence = 0, observe, scaleChanged, recordingChanged, languageChanged, shortcutsChanged;
  let recordingReads = 0, recordingDisposals = 0;
  let shortcutReads = 0, shortcutDisposals = 0;
  let inkChanged;
  const inkUpdates = [];
  let paused = 0, resumed = 0, stopped = 0;
  const native = {
    outerPosition: options.outerPosition ?? (async () => ({ x: -400, y: 100 })),
    scaleFactor: async () => 2,
    setPosition(value) {
      const result = deferred(); positions.push({ value, ...result }); return result.promise;
    },
    onScaleChanged: async callback => { scaleChanged = callback; return () => { scaleChanged = null; }; },
  };
  const h = createLibraryHarness({}, options.source ?? source, {
    search: "?window=control-panel&session=recording-1",
    strictEffects: options.strictEffects,
    document: { fonts: { ready: Promise.resolve() } },
    attachRef(node) {
      if (node.props.ref) node.props.ref.current = element;
    },
    globals: {
      ResizeObserver: class {
        constructor(callback) { observe = callback; }
        observe() {}
        disconnect() { observe = null; }
      },
      setTimeout(callback, delay) { const id = ++sequence; timers.set(id, { callback, delay }); return id; },
      clearTimeout(id) { timers.delete(id); },
    },
    modules: {
      "@tauri-apps/api/window": { getCurrentWindow: () => native },
      "@tauri-apps/api/dpi": { PhysicalPosition: class {
        constructor(x, y) { this.x = x; this.y = y; }
      } },
      "../lib/ipc": {
        api: {
          getRecordingState: async () => { recordingReads++; return options.recordingSnapshot ?? recording; },
          getShortcutSettings: async () => {
            shortcutReads++;
            return options.getShortcutSettings ? options.getShortcutSettings() : [];
          },
          positionRecordingControls(request) {
            const result = deferred();
            layouts.push({ request, ...result, resolve: (value = { maxWidth: options.maxWidth ?? 1000 }) => result.resolve(value) });
            return result.promise;
          },
          pauseRecording: async () => { paused++; },
          resumeRecording: async () => { resumed++; },
          stopRecording: async () => { stopped++; },
        },
        onRecordingState: async callback => {
          recordingChanged = callback;
          if (options.recordingSubscription) await options.recordingSubscription;
          return () => {
            recordingDisposals++;
            if (recordingChanged === callback) recordingChanged = null;
          };
        },
        onShortcutSettingsChanged: async callback => {
          shortcutsChanged = callback;
          if (options.shortcutSubscription) await options.shortcutSubscription;
          return () => {
            shortcutDisposals++;
            if (shortcutsChanged === callback) shortcutsChanged = null;
          };
        },
      },
      "../lib/recording-ink": {
        connectRecordingInk(sessionId, target, receive) {
          assert.equal(sessionId, "recording-1");
          assert.equal(target, "control-panel");
          inkChanged = receive;
          return {
            async set(patch) { inkUpdates.push(patch); return options.setInk?.(patch); },
            dispose() { if (inkChanged === receive) inkChanged = null; },
          };
        },
      },
      "../annotation/model": { COLOR_HEX: {}, COLOR_LABELS: { cherry: "Cherry", mint: "Mint", yellow: "Yellow", blue: "Blue" } },
      "lucide-react": { GripVertical: "grip" },
      "../i18n": { t: value => value, onLanguageChange(callback) {
        languageChanged = callback; return () => { languageChanged = null; };
      } },
    },
  });
  h.window.devicePixelRatio = 2.5;
  const component = h.mount("ControlPanelWindow", {});
  component.render();
  const flush = async (maxDelay = Infinity) => {
    await settleRequests();
    for (const [id, { callback, delay }] of [...timers]) {
      if (delay > maxDelay) continue;
      timers.delete(id);
      callback();
    }
    await settleRequests();
  };
  return { component, layouts, positions, window: h.window, size, flush, attributes,
    resize: () => observe(), scale: () => scaleChanged(), state: value => recordingChanged(value),
    language: () => languageChanged(),
    shortcuts: value => shortcutsChanged?.(value),
    ink: patch => inkChanged({ ready: true, hasMarks: false, tool: "mouse", color: "cherry", continuous: false, ...patch }),
    inkUpdates,
    shortcutListener: () => shortcutsChanged,
    recordingStats: () => ({ reads: recordingReads, disposals: recordingDisposals }),
    shortcutStats: () => ({ reads: shortcutReads, disposals: shortcutDisposals }),
    calls: () => ({ paused, resumed, stopped }),
    async ready() { await flush(); layouts.at(-1).resolve(); await flush(); },
  };
}
const surface = h => nodes(h.component.render()).find(node => node?.props?.className === "kiri-record-controls");
const controlButton = (h, label) => nodes(h.component.render()).find(node => node?.props?.["aria-label"] === label);
const shortcut = (action, label, status = "enabled") => ({ action, scope: "recording", label, status,
  defaultLabel: label, isDefault: true });
const pointer = (x, y, button = false) => ({ pointerId: 1, button: 0, screenX: x, screenY: y,
  target: { closest: () => button }, preventDefault() {}, currentTarget: { setPointerCapture() {} } });

for (const [name, lineEnding] of [["LF", "\n"], ["CRLF", "\r\n"]]) {
  test(`real recording controls mount and act with ${name} source line endings`, async () => {
    const normalized = file => read(file).replace(/\r?\n/g, lineEnding);
    const h = controls({ source: controlsSource(
      normalized("useRecordingControlsLayout.ts"), normalized("ControlPanelWindow.tsx"),
    ) });
    await h.ready();
    assert.ok(h.attributes.has("data-layout-ready"));
    assert.equal(h.layouts[0].request.sessionId, "recording-1");
    const pause = nodes(h.component.render()).find(node => node?.props?.["aria-label"] === "Pause Recording");
    pause.props.onClick();
    assert.equal(h.calls().paused, 1);
    h.component.unmount();
  });
}

test("natural content size includes padding, accessibility scale, and coalesces identical measurements", async () => {
  const h = controls();
  await h.ready();
  assert.deepEqual(h.layouts[0].request, { sessionId: "recording-1", width: 248, height: 52,
    contentScale: 2.5, preservePosition: false });
  h.resize(); h.resize(); await h.flush();
  assert.equal(h.layouts.length, 1);
  h.size.width = 312; h.resize(); await h.flush();
  assert.equal(h.layouts[1].request.width, 312);
  h.layouts[1].resolve(); await h.flush();
  h.window.devicePixelRatio = Number.NaN; h.scale(); await h.flush();
  assert.equal(h.layouts[2].request.contentScale, 1);
  h.component.unmount();
});

test("drag waits for an in-flight layout and clamps only after the final physical move", async () => {
  const h = controls(); await h.flush();
  const bar = surface(h);
  bar.props.onPointerDown(pointer(100, 100));
  bar.props.onPointerMove(pointer(150, 125));
  await h.flush();
  assert.equal(h.positions.length, 0, "origin and moves wait behind native placement");
  h.layouts[0].resolve(); await h.flush();
  assert.deepEqual({ ...h.positions[0].value }, { x: -300, y: 150 });
  bar.props.onPointerMove(pointer(175, 140));
  bar.props.onPointerUp(pointer(200, 150));
  h.size.width = 290; h.resize(); await h.flush();
  assert.equal(h.positions.length, 1);
  assert.equal(h.layouts.length, 1, "measurements cannot race an active drag");
  h.positions[0].resolve(); await h.flush();
  assert.deepEqual({ ...h.positions[1].value }, { x: -200, y: 200 });
  h.positions[1].resolve(); await h.flush();
  assert.equal(h.layouts.at(-1).request.preservePosition, true);
  assert.equal(h.layouts.at(-1).request.width, 290);
  h.component.unmount();
});

test("pointer release before the native origin arrives still applies the final drag point", async () => {
  const origin = deferred();
  const h = controls({ outerPosition: () => origin.promise }); await h.ready();
  const bar = surface(h);
  bar.props.onPointerDown(pointer(100, 100));
  bar.props.onPointerMove(pointer(130, 125));
  bar.props.onPointerUp(pointer(160, 150));
  await h.flush(); assert.equal(h.positions.length, 0);
  origin.resolve({ x: 100, y: 200 }); await h.flush();
  assert.deepEqual({ ...h.positions[0].value }, { x: 220, y: 300 });
  h.positions[0].resolve(); await h.flush();
  assert.equal(h.layouts.at(-1).request.preservePosition, true);
  h.component.unmount();
});

test("display scale change cancels stale scaled pointer updates before clamping", async () => {
  const h = controls(); await h.ready();
  const bar = surface(h);
  bar.props.onPointerDown(pointer(100, 100));
  bar.props.onPointerMove(pointer(125, 125)); await h.flush();
  bar.props.onPointerMove(pointer(200, 200));
  h.window.devicePixelRatio = 1; h.scale(); await h.flush();
  assert.equal(h.layouts.length, 1);
  h.positions[0].resolve(); await h.flush();
  assert.equal(h.positions.length, 1, "the queued old-scale pointer position is discarded");
  assert.equal(h.layouts.at(-1).request.contentScale, 1);
  assert.equal(h.layouts.at(-1).request.preservePosition, true);
  h.component.unmount();
});

test("button presses do not drag and a fresh recording never reuses another recording's position", async () => {
  const h = controls(); await h.ready();
  const bar = surface(h);
  bar.props.onPointerDown(pointer(100, 100, true));
  bar.props.onPointerMove(pointer(200, 200));
  bar.props.onPointerUp(pointer(200, 200)); await h.flush();
  assert.equal(h.positions.length, 0);
  h.component.unmount();
  const next = controls(); await next.ready();
  assert.equal(next.layouts[0].request.preservePosition, false);
  next.component.unmount();
});

test("unmount cancels queued drag writes and follow-up placement", async () => {
  const h = controls(); await h.ready();
  const bar = surface(h);
  bar.props.onPointerDown(pointer(100, 100));
  bar.props.onPointerMove(pointer(125, 125)); await h.flush();
  bar.props.onPointerUp(pointer(200, 200));
  h.component.unmount(); h.positions[0].resolve(); await h.flush();
  assert.equal(h.positions.length, 1);
  assert.equal(h.layouts.length, 1);
});

test("paused controls preserve elapsed time and expose Resume and explicit Stop", async () => {
  const h = controls(); await h.ready();
  h.state({ ...recording, isRecording: false, isPaused: true });
  const tree = nodes(h.component.render());
  assert.deepEqual(tree.find(node => node?.props?.role === "timer").props.children, ["02:17"]);
  const resume = tree.find(node => node?.props?.["aria-label"] === "Resume Recording");
  assert.equal(resume.props["aria-pressed"], true);
  resume.props.onClick();
  assert.equal(h.calls().resumed, 1);
  assert.ok(tree.includes("Stop Recording"));
  h.component.unmount();
});

test("ordinary typing and modified keys never pause or stop through the floating panel", async () => {
  const h = controls(); await h.ready(); h.component.render();
  let prevented = 0;
  for (const state of [recording, { ...recording, isRecording: false, isPaused: true },
    { ...recording, isRecording: false, isStarting: true }]) {
    h.state(state); h.component.render();
    for (const key of [" ", "Enter", "Escape"]) {
      for (const extra of [{}, { repeat: true }, { isComposing: true },
        { ctrlKey: true }, { metaKey: true }, { altKey: true }, { shiftKey: true }]) {
        h.window.dispatchEvent({ type: "keydown", key, code: key === " " ? "Space" : key,
          ...extra, preventDefault() { prevented++; } });
      }
    }
  }
  assert.equal(prevented, 0, "native focused-button keyboard activation remains available");
  assert.deepEqual(h.calls(), { paused: 0, resumed: 0, stopped: 0 });
  const cancel = nodes(h.component.render()).find(node => node?.props?.["aria-label"] === "Cancel");
  cancel.props.onClick();
  assert.equal(h.calls().stopped, 1, "startup still has an explicit accessible Cancel button");
  h.component.unmount();
});

test("recording tooltips show actual enabled bindings and follow pause, edits, and availability", async () => {
  const h = controls({ getShortcutSettings: async () => [
    shortcut("recordingPauseResume", "⇧⌥⌘P"), shortcut("recordingStop", "⇧⌥⌘S"),
  ] });
  await h.ready();
  assert.equal(controlButton(h, "Pause Recording").props.title, "Pause Recording · ⇧⌥⌘P");
  assert.equal(controlButton(h, "Stop and Save Recording").props.title, "Stop and Save Recording · ⇧⌥⌘S");
  h.state({ ...recording, isRecording: false, isPaused: true });
  h.shortcuts([shortcut("recordingPauseResume", "Ctrl+Alt+7"), shortcut("recordingStop", "Shift+Ctrl+S")]);
  assert.equal(controlButton(h, "Resume Recording").props.title, "Resume Recording · Ctrl+Alt+7");
  assert.equal(controlButton(h, "Stop and Save Recording").props.title, "Stop and Save Recording · Shift+Ctrl+S");
  for (const status of ["disabled", "occupied", "inactive", "systemManaged"]) {
    h.shortcuts([shortcut("recordingPauseResume", "P", status), shortcut("recordingStop", "S", status)]);
    assert.equal(controlButton(h, "Resume Recording").props.title, "Resume Recording");
    assert.equal(controlButton(h, "Stop and Save Recording").props.title, "Stop and Save Recording");
  }
  h.shortcuts([shortcut("recordingPauseResume", "⇧⌥⌘P"), shortcut("recordingStop", "⇧⌥⌘S")]);
  h.state({ ...recording, isRecording: false, isStarting: true });
  assert.equal(controlButton(h, "Pause Recording").props.title, "Preparing recording");
  assert.equal(controlButton(h, "Cancel").props.title, "Cancel");
  assert.equal(h.shortcutStats().reads, 1);
  assert.equal(h.layouts.length, 1, "tooltip changes do not change the native control dimensions");
  h.component.unmount(); await h.flush();
  assert.equal(h.shortcutStats().disposals, 1);
});

test("closing controls before recording listener registration skips the snapshot and disposes once", async () => {
  const subscription = deferred();
  const h = controls({ recordingSubscription: subscription.promise });
  h.component.unmount();
  h.state(recording);
  subscription.resolve();
  await h.flush();
  assert.deepEqual(h.recordingStats(), { reads: 0, disposals: 1 });
});

test("StrictMode only hydrates the live recording listener", async () => {
  const h = controls({ strictEffects: true });
  await h.ready();
  assert.deepEqual(h.recordingStats(), { reads: 1, disposals: 1 });
  assert.equal(controlButton(h, "Pause Recording").props.disabled, false);
  h.component.unmount();
  await h.flush();
  assert.deepEqual(h.recordingStats(), { reads: 1, disposals: 2 });
});

test("a pause event takes priority over an outstanding recording snapshot", async () => {
  const snapshot = deferred();
  const h = controls({ recordingSnapshot: snapshot.promise });
  await h.ready();
  h.state({ ...recording, isPaused: true });
  snapshot.resolve(recording);
  await h.flush();
  assert.equal(controlButton(h, "Resume Recording").props.disabled, false);
  h.component.unmount();
  await h.flush();
});

test("countdown cancellation ignores duplicate Escape, permits retry and stops late readiness", async () => {
  const ready = deferred(), first = deferred(), retry = deferred();
  const calls = [];
  let complete, starts = 0;
  const harness = createLibraryHarness({}, 'import React from "react";\n' + read("CountdownWindow.tsx"), {
    search: "?session=countdown-1",
    modules: {
      "../lib/ipc": { api: {
        recordingCountdownReady: () => ready.promise,
        cancelRecordingFlow(id) {
          calls.push(id);
          return calls.length === 1 ? first.promise : retry.promise;
        },
        beginRecording: async () => { starts++; },
      } },
      "./countdown-clock.js": { createCountdownClock({ onComplete }) {
        complete = onComplete;
        return { stop() {}, start() { onComplete(); } };
      } },
      "../i18n": { t: key => key, fmt: key => key },
    },
  });
  harness.window.matchMedia = () => ({ matches: false });
  const component = harness.mount("CountdownWindow", {});
  const button = () => nodes(component.render()).find(node => node?.type === "button");
  let prevented = 0;
  const escape = () => harness.window.dispatchEvent({ type: "keydown", key: "Escape", preventDefault() { prevented++; } });
  button().props.onClick();
  escape();
  assert.equal(button().props.disabled, true);
  first.reject(new Error("bridge rejected cancel"));
  await settleRequests();
  assert.equal(button().props.disabled, false);
  assert.ok(nodes(component.render()).some(node => node?.props?.role === "alert"));
  escape();
  ready.resolve();
  await settleRequests();
  complete();
  assert.equal(starts, 0);
  assert.deepEqual(calls, ["countdown-1", "countdown-1"]);
  retry.resolve();
  await settleRequests();
  assert.equal(prevented, 2);
  component.unmount();
  escape();
  assert.equal(prevented, 2);
  complete();
  assert.equal(starts, 0);
  assert.equal(calls.length, 2);
});

test("a shortcut event wins over a late initial snapshot", async () => {
  const snapshot = deferred();
  const h = controls({ getShortcutSettings: () => snapshot.promise });
  await h.ready();
  h.shortcuts([shortcut("recordingPauseResume", "Alt+8"), shortcut("recordingStop", null, "disabled")]);
  snapshot.resolve([shortcut("recordingPauseResume", "⇧⌥⌘P"), shortcut("recordingStop", "⇧⌥⌘S")]);
  await h.flush();
  assert.equal(controlButton(h, "Pause Recording").props.title, "Pause Recording · Alt+8");
  assert.equal(controlButton(h, "Stop and Save Recording").props.title, "Stop and Save Recording");
  h.component.unmount(); await h.flush();
});

test("unmount during shortcut subscription disposes it without starting a snapshot request", async () => {
  const subscription = deferred();
  const h = controls({ shortcutSubscription: subscription.promise });
  await h.ready();
  const lateEvent = h.shortcutListener();
  h.component.unmount();
  lateEvent([shortcut("recordingPauseResume", "Alt+9")]);
  subscription.resolve(); await h.flush();
  assert.deepEqual(h.shortcutStats(), { reads: 0, disposals: 1 });
});


test("a narrow work area uses compact controls and a larger monitor restores the natural label width", async () => {
  const h = controls({ maxWidth: 200 });
  await h.ready();
  assert.equal(h.layouts[0].request.width, 248, "first measurement is not limited by the initial native window");
  assert.equal(h.layouts[1].request.width, 184);
  assert.ok(h.attributes.has("data-compact"));
  assert.ok(h.attributes.has("data-layout-ready"));
  h.layouts[1].resolve(); await h.flush();
  h.resize(); await h.flush();
  assert.equal(h.layouts.length, 2, "compact measurement does not oscillate with native resizing");
  h.scale(); await h.flush();
  h.layouts.at(-1).resolve({ maxWidth: 1000 }); await h.flush();
  assert.equal(h.layouts.at(-1).request.width, 248);
  assert.equal(h.attributes.has("data-compact"), false, "mode is not locked to its own small viewport");
  h.component.unmount();
});

test("extreme scaling keeps both recording actions reachable at a 96 CSS pixel limit", async () => {
  const h = controls({ maxWidth: 96 });
  await h.ready();
  assert.equal(h.layouts.at(-1).request.width, 96);
  assert.ok(h.attributes.has("data-minimal"));
  const buttons = nodes(h.component.render()).filter(node => node?.type === "button");
  assert.equal(buttons.length, 2);
  assert.deepEqual(buttons.map(node => node.props["aria-label"]), ["Pause Recording", "Stop and Save Recording"]);
  buttons[1].props.onClick();
  assert.equal(h.calls().stopped, 1);
  h.component.unmount();
});


test("shorter translated labels leave compact mode even without a parent resize", async () => {
  const h = controls({ maxWidth: 220 }); await h.ready();
  h.layouts.at(-1).resolve(); await h.flush();
  assert.ok(h.attributes.has("data-compact"));
  h.size.width = 204; h.language(); await h.flush();
  assert.equal(h.attributes.has("data-compact"), false);
  assert.equal(h.layouts.at(-1).request.width, 204);
  h.component.unmount();
});

test("ink controls wait for native readiness, use live bindings and never displace the Stop action", async () => {
  const h = controls({ strictEffects: true });
  await h.ready();
  assert.equal(controlButton(h, "Annotate"), undefined);
  h.ink({ ready: false });
  assert.equal(controlButton(h, "Annotate"), undefined);
  h.ink({});
  h.shortcuts([shortcut("recordingDraw", "Alt+D"), shortcut("recordingClear", "Alt+C")]);
  const clear = () => controlButton(h, "Clear Recording Annotations");
  const trigger = () => controlButton(h, "Annotate");
  assert.equal(trigger().props.title, "Annotate · Alt+D");
  assert.equal(clear().props.title, "Clear Recording Annotations · Alt+C");
  assert.ok(clear().props.disabled);
  trigger().props.onClick();
  assert.deepEqual(h.inkUpdates.at(-1), { tool: "pen", continuous: false });
  assert.equal(trigger().props["aria-expanded"], false, "wait for native mouse capture");
  h.ink({ tool: "pen" });
  assert.equal(trigger().props["aria-expanded"], true);
  assert.equal(controlButton(h, "Pen").props["aria-pressed"], true);
  controlButton(h, "Arrow").props.onClick();
  assert.deepEqual(h.inkUpdates.at(-1), { tool: "arrow" });
  h.ink({ tool: "arrow" });
  h.ink({ hasMarks: true });
  assert.equal(controlButton(h, "Mouse").props["aria-pressed"], true);
  assert.equal(trigger().props["aria-expanded"], true);
  controlButton(h, "Keep drawing").props.onClick();
  assert.deepEqual(h.inkUpdates.at(-1), { tool: "arrow", continuous: true });
  h.ink({ tool: "arrow", hasMarks: true, continuous: true });
  controlButton(h, "Blue").props.onClick();
  assert.deepEqual(h.inkUpdates.at(-1), { color: "blue" });
  controlButton(h, "Undo").props.onClick();
  assert.deepEqual(h.inkUpdates.at(-1), { action: "undo" });
  trigger().props.onClick();
  assert.deepEqual(h.inkUpdates.at(-1), { tool: "mouse", continuous: false });
  h.ink({ hasMarks: true });
  await settleRequests();
  assert.equal(trigger().props["aria-expanded"], false);
  assert.equal(clear().props.disabled, false, "collapsed controls still clear persistent marks");
  clear().props.onClick();
  assert.deepEqual(h.inkUpdates.at(-1), { action: "clear" });
  h.ink({ tool: "pen" });
  assert.equal(trigger().props["aria-expanded"], true, "a shortcut can re-open the palette");
  h.state({ ...recording, isRecording: false, isPaused: true });
  assert.ok(trigger().props.disabled);
  assert.equal(controlButton(h, "Mouse"), undefined);
  controlButton(h, "Stop and Save Recording").props.onClick();
  assert.equal(h.calls().stopped, 1);
  h.component.unmount();
});

test("a bottom-anchored panel expands up and updates when dragged", async () => {
  const h = controls();
  await h.flush();
  h.layouts[0].resolve({ maxWidth: 500, expandUp: true });
  await h.flush();
  assert.ok(h.attributes.has("data-expand-up"));
  h.size.height = 120;
  h.resize(); await h.flush();
  h.layouts.at(-1).resolve({ maxWidth: 500, expandUp: false });
  await h.flush();
  assert.equal(h.attributes.has("data-expand-up"), false);
  h.component.unmount();
});

test("a stationary timer stays anchored across pen, hint expiry and pause, but resets on a DPI change", async () => {
  const h = controls();
  h.size.width = 354;
  const placement = { maxWidth: 1264, movable: true, expandUp: false };
  await h.flush();
  assert.equal(h.layouts.at(-1).request.preservePosition, false);
  h.layouts.at(-1).resolve(placement); await h.flush();
  for (const height of [123, 100, 52]) {
    h.size.height = height;
    h.resize(); await h.flush();
    const layout = h.layouts.at(-1);
    assert.equal(layout.request.height, height);
    assert.equal(layout.request.preservePosition, true, "do not search for another side of the selection");
    assert.equal(layout.request.expandUp, false);
    layout.resolve(placement); await h.flush();
  }
  h.window.devicePixelRatio = 1;
  h.scale(); await h.flush();
  assert.equal(h.layouts.at(-1).request.preservePosition, false, "remeasure the recording display at its new scale");
  h.component.unmount();
});

test("fixed recording controls always use native outside-capture placement", async () => {
  const h = controls();
  await h.flush();
  h.layouts.at(-1).resolve({ maxWidth: 1264, movable: false });
  await h.flush();
  h.size.height = 123;
  h.resize(); await h.flush();
  assert.equal(h.layouts.at(-1).request.preservePosition, false);
  h.component.unmount();
});

test("upward expansion keeps Stop anchored through wider labels and a disappearing outer hint", async () => {
  const h = controls();
  const placement = { maxWidth: 500, expandUp: true };
  await h.flush();
  h.layouts.at(-1).resolve(placement);
  await h.flush();
  h.ink({ tool: "pen" });
  const hasHint = () => nodes(h.component.render()).some(node => node?.props?.role === "status");
  assert.ok(hasHint());
  h.size.width = 354;
  h.size.height = 123;
  h.resize(); await h.flush(4999);
  assert.ok(h.attributes.has("data-expand-up"), "anchor survives while native resize is pending");
  assert.equal(h.layouts.at(-1).request.width, 354);
  assert.equal(h.layouts.at(-1).request.height, 123);
  assert.equal(h.layouts.at(-1).request.expandUp, true);
  assert.equal(controlButton(h, "Stop and Save Recording").props.disabled, false);
  h.layouts.at(-1).resolve(placement); await h.flush(4999);
  assert.ok(hasHint());
  await h.flush(5000);
  assert.equal(hasHint(), false);
  assert.equal(controlButton(h, "Pen").props["aria-pressed"], true);
  h.size.height = 100;
  h.resize(); await h.flush();
  assert.equal(h.layouts.at(-1).request.height, 100);
  assert.equal(h.layouts.at(-1).request.expandUp, true);
  h.layouts.at(-1).resolve(placement); await h.flush();
  assert.ok(h.attributes.has("data-expand-up"));
  h.component.unmount();

  // The hook harness does not lay out CSS. Check the actual viewport anchors
  // and that the disappearing grid item is outside the tool row.
  const css = read("recording-ink.css");
  assert.match(css, /\[data-layout-ready\][^{]*\{[^}]*position:\s*absolute;[^}]*right:\s*0;/);
  assert.match(css, /\[data-expand-up\][^{]*\{[^}]*top:\s*auto;[^}]*bottom:\s*0;/);
  assert.match(css, /\[data-expand-up\] \.kiri-ink-palette\s*\{[^}]*display:\s*grid;/);
  assert.match(css, /\[data-expand-up\] \.kiri-ink-palette > \.kiri-ink-hint\s*\{\s*order:\s*-1;/);
});

test("at 96px the four main actions and ink failure feedback remain available", async () => {
  const h = controls({ maxWidth: 96, setInk() { throw new Error("capture lost"); } });
  await h.ready();
  h.layouts.at(-1).resolve(); await h.flush();
  h.ink({ tool: "pen" });
  const buttons = nodes(surface(h)).filter(node => node?.type === "button");
  assert.deepEqual(buttons.map(node => node.props["aria-label"]), [
    "Pause Recording", "Annotate", "Clear Recording Annotations", "Stop and Save Recording",
  ]);
  assert.ok(h.attributes.has("data-minimal"));
  controlButton(h, "Arrow").props.onClick();
  await settleRequests();
  const tree = nodes(h.component.render());
  assert.equal(tree.find(node => node?.props?.role === "alert").props.children[0], "Recording annotations unavailable");
  assert.equal(tree.some(node => node?.props?.role === "status"), false);
  controlButton(h, "Stop and Save Recording").props.onClick();
  assert.equal(h.calls().stopped, 1);
  h.component.unmount();

  const css = read("recording-ink.css");
  assert.match(css, /\[data-minimal\]\s*\{[^}]*padding-inline:\s*clamp\(0px,[^;]*- 96px\) \/ 2,/);
  assert.match(css, /\[data-minimal\] \.kiri-record-controls button\s*\{\s*width:\s*25%;/);
  assert.match(css, /\.kiri-ink-hint\[role=status\]\s*\{\s*display:\s*none;/);
  assert.doesNotMatch(css, /\.kiri-ink-hint(?:\[role=alert\])?\s*\{[^}]*display:\s*none;/);
});
