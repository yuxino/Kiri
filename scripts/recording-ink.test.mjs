import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { createLibraryHarness, settleRequests } from "./helpers/library-render-harness.mjs";

// Exercise the real renderer + IPC client. Only Tauri, canvas and time are
// simulated, without installing hooks or touching a capture library.
const read = path => readFileSync(new URL("../src/" + path, import.meta.url), "utf8");
const source = 'import React from "react";\n' + read("lib/recording-ink.ts") +
  read("windows/RecordingInkWindow.tsx").replace(/^import .* from "..\/lib\/recording-ink";\r?\n/m, "");
class Path {
  commands = [];
  moveTo(...args) { this.commands.push(["move", ...args]); }
  lineTo(...args) { this.commands.push(["line", ...args]); }
  rect(...args) { this.commands.push(["rect", ...args]); }
}

async function mount() {
  let now = 0, sequence = 0, revision = 0;
  const listeners = new Set(), handlers = new Map(), frames = new Map(), timers = new Map(), intervals = new Map();
  const reports = [], strokes = [], ready = [];
  const initial = { sessionId: "ink-1", tool: "mouse", ready: true, continuous: false, color: "cherry",
    hasMarks: false, clearId: 0, undoId: 0, revision: 0 };
  let native = initial;
  const dispatch = payload => listeners.forEach(receive => receive({ payload }));
  const state = patch => { native = { ...native, revision: ++revision, ...patch }; dispatch(native); };
  const context = {
    clearRect() { strokes.length = 0; },
    setTransform(...args) { this.transform = args; },
    stroke(path) {
      if (this.lineWidth === 4) strokes.push({ path: path.commands.slice(), alpha: this.globalAlpha, color: this.strokeStyle });
    },
  };
  const canvas = {
    style: {}, getContext: () => context,
    setPointerCapture(id) { this.captured = id; },
    addEventListener(name, listener) { handlers.set(name, listener); },
    removeEventListener(name, listener) { if (handlers.get(name) === listener) handlers.delete(name); },
  };
  const h = createLibraryHarness({}, source, {
    strictEffects: true, devicePixelRatio: 2,
    attachRef(node) { if (node.props.ref) node.props.ref.current = canvas; },
    globals: {
      Path2D: Path, performance: { now: () => now },
      setInterval(fn, delay) { assert.equal(delay, 500); intervals.set(++sequence, fn); return sequence; },
      clearInterval(id) { intervals.delete(id); },
      setTimeout(fn, delay) { timers.set(++sequence, { fn, at: now + delay }); return sequence; },
      clearTimeout(id) { timers.delete(id); },
    },
    modules: {
      "../annotation/model": { COLOR_HEX: { cherry: "red", blue: "blue", mint: "mint" } },
      "@tauri-apps/api/event": {
        async listen(name, receive, { target }) {
          assert.equal(target, "recording-ink");
          assert.equal(name, "recording-ink-state");
          listeners.add(receive);
          return () => listeners.delete(receive);
        },
      },
      "@tauri-apps/api/core": {
        async invoke(command, args) {
          if (command === "recording_ink_ready") {
            ready.push(args);
            return initial;
          }
          assert.equal(command, "report_recording_ink");
          reports.push(args);
          return native;
        },
      },
    },
  });
  Object.assign(h.window, {
    innerWidth: 520, innerHeight: 280,
    requestAnimationFrame(fn) { frames.set(++sequence, fn); return sequence; },
    cancelAnimationFrame(id) { frames.delete(id); },
  });
  const component = h.mount("RecordingInkWindow", { sessionId: "ink-1" });
  assert.equal(component.render().type, "canvas");
  await settleRequests();
  assert.deepEqual(ready, [{ sessionId: "ink-1" }], "StrictMode does not start an abandoned session");
  return {
    canvas, context, strokes, reports, dispatch, state, window: h.window,
    tick(ms = 0) {
      now += ms;
      for (const [id, { fn, at }] of [...timers]) if (at <= now) { timers.delete(id); fn(); }
      for (const [id, fn] of [...frames]) { frames.delete(id); fn(); }
    },
    heartbeat() { for (const fn of intervals.values()) fn(); },
    send(type, x = 20, y = 24, extra = {}) {
      handlers.get(type)({ clientX: x, clientY: y, pointerId: 7, button: 0, buttons: 1, preventDefault() {}, ...extra });
    },
    async close() {
      component.unmount();
      await settleRequests();
      for (const pending of [listeners, handlers, frames, timers, intervals]) assert.equal(pending.size, 0);
    },
  };
}

test("single stroke uses logical points, releases immediately, then fades in the last 300 ms", async () => {
  const h = await mount();
  assert.deepEqual([h.canvas.width, h.canvas.height], [1040, 560]);
  assert.deepEqual(h.context.transform, [2, 0, 0, 2, 0, 0]);
  h.send("pointerdown");
  assert.equal(h.canvas.captured, undefined, "native mouse mode does not draw");
  h.state({ tool: "pen" });
  h.send("pointerdown");
  h.send("pointermove", 70, 90);
  h.tick();
  assert.deepEqual(h.strokes[0].path.at(-1), ["line", 70, 90]);
  assert.equal(h.reports.length, 0, "drawing never sends point updates");
  h.send("pointerup", 74, 92);
  assert.deepEqual(h.reports, [{ sessionId: "ink-1", revision: 1, hasMarks: true, release: true }]);
  h.send("lostpointercapture");
  assert.equal(h.reports.length, 1);
  h.state({ tool: "mouse", hasMarks: true });
  h.tick(2699);
  assert.equal(h.strokes[0].alpha, 1);
  h.heartbeat();
  assert.equal(h.reports.at(-1).release, false);
  h.tick(151);
  assert.equal(h.strokes[0].alpha, 0.5);
  h.tick(150);
  assert.equal(h.strokes.length, 0);
  assert.equal(h.reports.at(-1).hasMarks, false);
  await h.close();
});

test("persistent strokes retain color and shape through tool changes, undo, mouse mode and clear", async () => {
  const h = await mount();
  h.state({ tool: "arrow", color: "blue", continuous: true });
  h.send("pointerdown");
  h.send("pointerup", 160, 24);
  assert.equal(h.strokes[0].path.filter(([op]) => op === "line").length, 3);
  assert.equal(h.reports.at(-1).release, false);
  h.state({ tool: "rectangle", color: "mint", hasMarks: true });
  h.send("pointerdown");
  h.send("pointerup", 10, 5);
  h.tick(8000);
  assert.deepEqual(h.strokes.map(item => item.color), ["blue", "mint"]);
  assert.deepEqual(h.strokes[1].path, [["rect", 20, 24, -10, -19]]);
  h.state({ undoId: 1 });
  assert.equal(h.strokes.length, 1);
  h.send("pointerdown", 0, 0, { button: 2 });
  assert.equal(h.reports.at(-1).release, true);
  h.state({ tool: "mouse" });
  assert.equal(h.strokes.length, 1);
  h.state({ clearId: 1, hasMarks: false });
  assert.equal(h.strokes.length, 0);
  await h.close();
});

test("pause cancels a draft and a stale revision or session cannot put the window back in drawing mode", async () => {
  const h = await mount();
  h.state({ tool: "pen", continuous: true });
  h.send("pointerdown");
  h.send("pointermove");
  h.tick();
  assert.equal(h.strokes.length, 1);
  h.state({ clearId: 1, tool: "mouse", hasMarks: false });
  h.dispatch({ sessionId: "ink-1", revision: 1, tool: "arrow", ready: true });
  h.dispatch({ sessionId: "another", revision: 11, tool: "pen", ready: true });
  h.send("pointerup");
  h.send("pointerdown");
  h.tick();
  assert.equal(h.strokes.length, 0);
  assert.equal(h.canvas.style.cursor, "default");
  assert.equal(h.reports.length, 0);
  await h.close();
});

test("a lost drag or right click releases the mouse and cancels the uncommitted stroke", async () => {
  for (const action of ["pointercancel", "lostpointercapture", "contextmenu", "blur"]) {
    const h = await mount();
    h.state({ tool: "pen", continuous: true });
    h.send("pointerdown");
    h.send("pointermove", 65, 42);
    h.tick();
    if (action === "blur") h.window.dispatchEvent({ type: action });
    else h.send(action);
    assert.equal(h.strokes.length, 0);
    assert.equal(h.reports.at(-1).release, true);
    h.state({ color: "blue" });
    h.heartbeat();
    assert.equal(h.reports.at(-1).revision, 2, "an intervening update does not lose the release request");
    assert.equal(h.reports.at(-1).release, true);
    await h.close();
  }
});
