import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { createLibraryHarness, nodes, settleRequests } from "./helpers/library-render-harness.mjs";

// Exercise the real KeysWindow with the shared hook harness: the Tauri event
// source and the display timer are the only boundaries replaced here.
const source = 'import React from "react";\n' +
  readFileSync(new URL("../src/windows/KeysWindow.tsx", import.meta.url), "utf8");

function overlay() {
  const listeners = new Map();
  const timers = new Map();
  let nextTimer = 1;
  const harness = createLibraryHarness({}, source, {
    modules: {
      "@tauri-apps/api/event": {
        listen(name, handler, options) {
          assert.equal(options?.target, "keys");
          listeners.set(name, handler);
          return Promise.resolve(() => listeners.delete(name));
        },
      },
    },
    globals: {
      setTimeout(callback, delay) {
        const id = nextTimer++;
        timers.set(id, { callback, delay });
        return id;
      },
      clearTimeout(id) {
        timers.delete(id);
      },
    },
  });
  const component = harness.mount("KeysWindow", {});
  // Mounting alone does not run effects; the first render subscribes.
  component.render();
  const pill = () => nodes(component.render())
    .find(node => node?.props?.["data-testid"] === "keys-combo");
  return {
    component,
    listeners,
    timers,
    press: (payload) => listeners.get("keys-press")?.({ payload }),
    shown: () => pill()?.props.children[0] ?? null,
    hidden: () => pill() === undefined,
    run: (id) => {
      const timer = timers.get(id);
      assert.ok(timer, `timer ${id} should still be pending`);
      timers.delete(id);
      timer.callback();
    },
    pending: () => [...timers.entries()],
  };
}

test("the keystroke overlay stays empty until the backend reports a key press", () => {
  const o = overlay();
  assert.equal(o.listeners.size, 1, "the overlay subscribes to the keys-press event");
  assert.ok(o.hidden(), "nothing is shown before the first key press");
  assert.deepEqual(o.pending(), [], "no display timer runs while the overlay is empty");

  o.press({ combo: "⇧⌘A" });
  assert.equal(o.shown(), "⇧⌘A");
  assert.equal(o.pending().length, 1);
  assert.ok(o.pending()[0][1].delay >= 1000 && o.pending()[0][1].delay <= 3000, "one press stays readable for a moment");

  o.press({ combo: "Shift+Ctrl+A" });
  assert.equal(o.shown(), "Shift+Ctrl+A", "a newer combination replaces the previous one");
  assert.equal(o.pending().length, 1, "only the newest display timer stays pending");

  o.run(o.pending()[0][0]);
  assert.ok(o.hidden(), "the combination hides once its display window ends");
  assert.deepEqual(o.pending(), []);
  o.component.unmount();
});

test("a newer key press restarts the display window instead of flickering out", () => {
  const o = overlay();
  o.press({ combo: "A" });
  const [first] = o.pending();
  o.press({ combo: "B" });
  const [second] = o.pending();
  assert.notEqual(second[0], first[0], "the newer press schedules its own timer");
  assert.equal(o.timers.has(first[0]), false, "the superseded timer is cleared");
  assert.equal(o.shown(), "B");
  o.run(second[0]);
  assert.ok(o.hidden());
  o.component.unmount();
});

test("malformed payloads never reach the screen", () => {
  const o = overlay();
  for (const payload of [undefined, null, {}, { combo: "" }, { combo: 42 }, { combo: { keys: ["A"] } }]) {
    o.press(payload);
    assert.ok(o.hidden(), JSON.stringify(payload ?? null));
  }
  assert.deepEqual(o.pending(), [], "an ignored payload never schedules a display timer");
  o.press({ combo: "Enter" });
  assert.equal(o.shown(), "Enter");
  o.component.unmount();
});

test("unmounting removes the event listener and the pending display timer", async () => {
  const o = overlay();
  o.press({ combo: "Space" });
  assert.equal(o.pending().length, 1);
  o.component.unmount();
  await settleRequests();
  assert.equal(o.listeners.size, 0, "the keys-press listener is released");
  assert.deepEqual(o.pending(), [], "a pending display timer cannot fire after unmount");
});
