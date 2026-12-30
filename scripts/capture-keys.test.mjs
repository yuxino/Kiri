import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, nodes, settleRequests } from "./helpers/library-render-harness.mjs";
import {
  captureActionForEvent, captureKeyConflict, captureKeyFromEvent, captureToolTitle, CAPTURE_KEYS, DEFAULT_CAPTURE_KEYS,
  resolveCaptureKeys,
} from "../src/lib/capture-keys.js";

const press = (key, patch = {}) => ({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...patch });
const action = (keys, key, patch, scope = "capture") => captureActionForEvent(keys, press(key, patch), scope);

test("defaults match the previous fixed keys", () => {
  assert.deepEqual(resolveCaptureKeys({}), DEFAULT_CAPTURE_KEYS);
  for (const [key, expected] of Object.entries({ v: "select", p: "pen", r: "rectangle", l: "line", a: "arrow", t: "text",
    b: "label", n: "callout", m: "mosaic", w: "watermark" })) {
    for (const scope of ["capture", "editor"]) {
      assert.equal(action(DEFAULT_CAPTURE_KEYS, key, {}, scope), expected);
      assert.equal(action(DEFAULT_CAPTURE_KEYS, key.toUpperCase(), { shiftKey: true }, scope), expected, "Shift never blocked tools");
      assert.equal(action(DEFAULT_CAPTURE_KEYS, key.toUpperCase(), {}, scope), expected, "Caps Lock");
    }
  }
  assert.equal(action(DEFAULT_CAPTURE_KEYS, "c"), null);
  assert.equal(action(DEFAULT_CAPTURE_KEYS, "c", {}, "editor"), "crop");
  assert.equal(action(DEFAULT_CAPTURE_KEYS, "Return"), "finish");
  assert.equal(action(DEFAULT_CAPTURE_KEYS, "Enter", { shiftKey: true }), "copyOnly");
});

test("keys follow the active layout and exclude fixed commands and navigation", () => {
  assert.equal(captureKeyFromEvent(press("é")), "É");
  assert.equal(captureKeyFromEvent(press("ф")), "Ф");
  assert.equal(captureKeyFromEvent(press("1", { shiftKey: true })), "1", "French digits need Shift");
  assert.equal(captureKeyFromEvent(press("F2", { shiftKey: true })), "Shift+F2");
  for (const key of ["Escape", "Tab", "Delete", "Backspace", "ArrowUp", " ", "+", "Dead", "Shift", "F25"]) {
    assert.equal(captureKeyFromEvent(press(key)), null, key);
  }
  for (const modifier of ["ctrlKey", "metaKey", "altKey"]) assert.equal(captureKeyFromEvent(press("z", { [modifier]: true })), null);
});

test("one key can serve different windows but never two actions in the same window", () => {
  assert.equal(captureKeyConflict(DEFAULT_CAPTURE_KEYS, "copyOnly", "C"), null, "crop only exists in the editor");
  assert.equal(captureKeyConflict(DEFAULT_CAPTURE_KEYS, "copyOnly", "P"), "pen");
  const keys = resolveCaptureKeys({ copyOnly: "C" });
  assert.equal(action(keys, "c"), "copyOnly");
  assert.equal(action(keys, "c", {}, "editor"), "crop");
  assert.equal(action(keys, "Enter", { shiftKey: true }), null, "the replaced key must not save to the library");
});

test("saved choices win over defaults and cleared keys stay cleared", () => {
  const keys = resolveCaptureKeys({ watermark: "P", arrow: null, removedAction: "Q" });
  assert.equal(keys.watermark, "P");
  assert.equal(keys.pen, null);
  assert.equal(keys.arrow, null);
  assert.equal("removedAction" in keys, false);
  assert.equal(action(keys, "P", { shiftKey: true }), "watermark");
  const shifted = resolveCaptureKeys({ copyOnly: "Shift+P" });
  assert.equal(action(shifted, "P", { shiftKey: true }), "copyOnly", "an exact match wins");
  assert.equal(action(shifted, "p"), "pen");
});

test("tool names only advertise their built-in letter while it is active", () => {
  assert.equal(captureToolTitle("Pen (P)", "pen", DEFAULT_CAPTURE_KEYS), "Pen (P)");
  const keys = resolveCaptureKeys({ pen: "Q" });
  assert.equal(captureToolTitle("Pen (P)", "pen", keys), "Pen");
  assert.equal(captureToolTitle("画笔（P）", "pen", keys), "画笔");
});

const settingsSource = 'import React from "react";\n' +
  readFileSync(new URL("../src/settings/CaptureKeysSettings.tsx", import.meta.url), "utf8");
async function settings(initial = {}, overrides = {}) {
  const saves = [];
  let changed;
  const api = { getCaptureKeys: async () => initial, setCaptureKeys: async keys => { saves.push(keys); }, ...overrides };
  const harness = createLibraryHarness({}, settingsSource, { modules: {
    "../lib/ipc": { api, onCaptureKeysChanged: async handler => { changed = handler; return () => {}; } },
    "../i18n": { t: key => key, fmt: (key, ...args) => key.replace(/%@/g, () => args.shift()) },
    "lucide-react": { RotateCcw: "reset-icon", X: "clear-icon" },
  } });
  const page = harness.mount("CaptureKeysSettings", {});
  page.render(); await settleRequests();
  const row = name => nodes(page.render()).find(node => node?.props?.["data-capture-key"] === name);
  const part = (name, className) => nodes(row(name)).find(node => node?.props?.className === className);
  const recorder = name => part(name, "kiri-shortcut-recorder");
  return { page, saves, harness, row, part, recorder, change: keys => changed(keys),
    edit: name => recorder(name).props.onClick({ currentTarget: { focus() {} } }),
    async key(name, key, patch = {}) {
      const event = { ...press(key, patch), repeat: false, nativeEvent: { isComposing: false },
        preventDefault() { this.prevented = true; }, stopPropagation() {} };
      recorder(name).props.onKeyDown(event); await settleRequests();
      return event;
    },
    alert: name => nodes(row(name)).find(node => node?.props?.role === "alert")?.props.children.flat().join("") };
}

test("settings list every action and save only what differs from the defaults", async () => {
  const ui = await settings();
  for (const item of CAPTURE_KEYS) assert.ok(ui.row(item.action), item.action);
  assert.equal(ui.part("copyOnly", "kiri-shortcut-reset"), undefined);
  ui.edit("copyOnly");
  await ui.key("copyOnly", "c");
  assert.deepEqual(ui.saves, [{ copyOnly: "C" }]);
  assert.ok(ui.recorder("copyOnly").props["aria-label"].endsWith(": C"));
  assert.equal(ui.recorder("copyOnly").props["aria-pressed"], false);
  ui.part("pen", "kiri-shortcut-clear").props.onClick(); await settleRequests();
  assert.deepEqual(ui.saves.at(-1), { copyOnly: "C", pen: null });
  ui.part("copyOnly", "kiri-shortcut-reset").props.onClick(); await settleRequests();
  assert.deepEqual(ui.saves.at(-1), { pen: null });
  ui.page.unmount();
});

test("duplicate, unsupported and cancelled keys keep the saved binding", async () => {
  const ui = await settings();
  await ui.key("arrow", "q");
  assert.deepEqual(ui.saves, [], "keys do nothing until a field is being edited");
  ui.edit("arrow"); await ui.key("arrow", "p");
  assert.equal(ui.alert("arrow"), "This shortcut is already assigned to another action.");
  ui.edit("arrow"); await ui.key("arrow", "z", { ctrlKey: true });
  assert.equal(ui.alert("arrow"), "This key is not supported as a shortcut.");
  await ui.key("arrow", "Escape");
  assert.equal(ui.alert("arrow"), undefined);
  ui.edit("arrow");
  const tab = await ui.key("arrow", "Tab");
  assert.equal(tab.prevented, undefined, "Tab still moves focus");
  ui.edit("arrow"); ui.harness.window.dispatchEvent({ type: "blur" });
  await ui.key("arrow", "q");
  assert.deepEqual(ui.saves, []);
  assert.ok(ui.recorder("arrow").props["aria-label"].endsWith(": A"));
  ui.page.unmount();
});

test("a failed save reports the reason and keeps the previous key", async () => {
  const ui = await settings({ pen: "Q" }, { setCaptureKeys: async () => { throw "Could not save the shortcuts."; } });
  ui.edit("pen"); await ui.key("pen", "x");
  assert.equal(ui.alert("pen"), "Could not save the shortcuts.");
  assert.ok(ui.recorder("pen").props["aria-label"].endsWith(": Q"));
  ui.change({ pen: "Y" });
  assert.ok(ui.recorder("pen").props["aria-label"].endsWith(": Y"));
  ui.page.unmount();
});

test("a failed load cannot overwrite saved keys and offers a retry", async () => {
  let reads = 0;
  const ui = await settings({}, { getCaptureKeys: async () => { if (++reads === 1) throw new Error("ipc"); return { pen: "Q" }; } });
  assert.equal(ui.row("pen"), undefined);
  nodes(ui.page.render()).find(node => node?.type === "button").props.onClick(); await settleRequests();
  assert.ok(ui.recorder("pen").props["aria-label"].endsWith(": Q"));
  ui.page.unmount();
});
