// QA entry point only: the real keystroke overlay with an isolated event
// source. Never imported by the app and never listens to real key presses.
// Open with `?demo` to cycle through sample combinations, or call
// `__keysQa.press("⇧⌘A")` from the console.
import React from "react";
import { createRoot } from "react-dom/client";
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { KeysWindow } from "../../src/windows/KeysWindow";

const params = new URLSearchParams(location.search);
const combos = (params.get("combos") ?? "⇧⌘A,⇧⌘4,⌃C,⌘V,Space,↩,Shift+Ctrl+Esc")
  .split(",")
  .filter(Boolean);

mockIPC((command) => {
  throw new Error(`Unsupported QA command: ${command}`);
}, { shouldMockEvents: true });

const press = (combo: string) => emit("keys-press", { combo });
Object.assign(window, { __keysQa: { press, combos } });

createRoot(document.getElementById("root")!).render(<KeysWindow />);

if (params.has("demo")) {
  let index = 0;
  void press(combos[0]);
  setInterval(() => {
    index = (index + 1) % combos.length;
    void press(combos[index]);
  }, 900);
}
