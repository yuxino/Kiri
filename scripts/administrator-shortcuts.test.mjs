import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, nodes, settleRequests } from "./helpers/library-render-harness.mjs";

const toastSource = `import React from "react";\n${readFileSync(new URL("../src/windows/ToastWindow.tsx", import.meta.url), "utf8")}`;

const modules = { "lucide-react": { ShieldCheck: "shield-check" } };
const actionSource = `import React from "react";\n${readFileSync(new URL("../src/settings/AdministratorShortcutsAction.tsx", import.meta.url), "utf8")}`;
const relaunchButton = (action) =>
  nodes(action.render()).find((node) => node?.type === "button" && nodes(node).includes("Relaunch as Administrator"));

test("the administrator action stays hidden outside Windows", async () => {
  const harness = createLibraryHarness({
    getElevationStatus: async () => ({ supported: false, elevated: false }),
  }, actionSource, { modules });
  const action = harness.mount("AdministratorShortcutsAction", {});
  assert.equal(action.render(), null);
  await settleRequests();
  assert.equal(action.render(), null);
  action.unmount();
});

test("relaunching is one explicit request and a refusal keeps the window with its error", async () => {
  const calls = [];
  const harness = createLibraryHarness({
    getElevationStatus: async () => ({ supported: true, elevated: false }),
    // Tauri rejects a failed command with its plain message.
    relaunchAsAdministrator: async () => { calls.push("relaunch"); throw "Couldn't relaunch Kiri as administrator."; },
  }, actionSource, { modules });
  const action = harness.mount("AdministratorShortcutsAction", {});
  assert.equal(action.render(), null);
  await settleRequests();
  const explanation = "Windows blocks shortcuts from apps that are not elevated while an administrator window such as Task Manager is active. Relaunching asks Windows for permission; if you decline, Kiri starts again normally.";
  assert.ok(nodes(action.render()).includes(explanation), "the button is described by the full explanation");
  const button = relaunchButton(action);
  assert.equal(button.props.title, explanation);
  assert.equal(button.props.disabled, false);
  button.props.onClick(); button.props.onClick();
  await settleRequests();
  assert.deepEqual(calls, ["relaunch"], "the same interaction cannot dispatch twice");
  const failed = action.render();
  assert.ok(nodes(failed).includes("Couldn't relaunch Kiri as administrator."));
  assert.equal(relaunchButton(action).props.disabled, false, "a refusal must allow another attempt");
  action.unmount();
});

test("an elevated Kiri marks the working shortcuts without offering a relaunch", async () => {
  const harness = createLibraryHarness({
    getElevationStatus: async () => ({ supported: true, elevated: true }),
  }, actionSource, { modules });
  const action = harness.mount("AdministratorShortcutsAction", {});
  action.render(); await settleRequests();
  const tree = action.render();
  const status = nodes(tree).find((node) => node?.props?.className === "kiri-shortcuts-admin-status");
  assert.equal(status.props.role, "img");
  assert.equal(status.props["aria-label"], "Shortcuts also work while an administrator window such as Task Manager is active.");
  assert.equal(relaunchButton(action), undefined);
  action.unmount();
});

function mountToast(props) {
  const timers = [];
  const listeners = {};
  const harness = createLibraryHarness({}, toastSource, {
    modules: {
      "@tauri-apps/api/dpi": { LogicalSize: class {} },
      "@tauri-apps/api/event": { listen: async (name, handler) => { listeners[name] = handler; return () => {}; } },
      "@tauri-apps/api/window": { getCurrentWindow: () => ({
        hide: async () => {}, setSize: async () => {}, setIgnoreCursorEvents: async () => {},
      }) },
    },
  });
  harness.window.setTimeout = (callback, delay) => { timers.push(delay); return timers.length; };
  harness.window.clearTimeout = () => {};
  return { harness, timers, listeners, toast: harness.mount("ToastWindow", props) };
}

test("ordinary notices keep their short time and hints stay for their requested dwell", () => {
  const title = "Shortcuts are blocked while an administrator window is active. Relaunch Kiri as administrator.";
  for (const [dwellMs, expected] of [[undefined, 1200], ["6000", 6000], ["999999999", 30000], ["abc", 1200], ["0", 1200], ["-5", 1200]]) {
    const { timers, toast } = mountToast({ title, symbol: "exclamationmark.triangle", dwellMs });
    const tree = toast.render();
    assert.ok(nodes(tree).includes(title), `${dwellMs}`);
    assert.deepEqual(timers, [expected], `${dwellMs}`);
    toast.unmount();
  }
});

test("a hint delivered to the resident toast window uses its own dwell", async () => {
  const { timers, listeners, toast } = mountToast({});
  toast.render(); await settleRequests();
  assert.ok(listeners.toast, "the resident window listens for later notices");
  listeners.toast({ payload: { id: "hint", title: "Shortcuts are blocked while an administrator window is active. Relaunch Kiri as administrator.", symbol: "exclamationmark.triangle", dwellMs: 6000 } });
  toast.render();
  assert.deepEqual(timers, [6000]);
  toast.unmount();
});
