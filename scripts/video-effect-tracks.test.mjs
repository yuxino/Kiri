import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, nodes } from "./helpers/library-render-harness.mjs";
import { videoTimeLabel } from "../src/windows/video-trim.js";

const source = `import React from "react";\n${readFileSync(new URL("../src/windows/VideoEffectTracks.tsx", import.meta.url), "utf8")}`;

test("effect edge sliders announce the timeline clock and keep arrow keys", () => {
  const harness = createLibraryHarness({}, source, {
    modules: {
      "../i18n": { t: (key) => key, fmt: (key, ...args) => `${key}:${args.join(",")}` },
      "./video-effects": {
        clamp: (value, min, max) => Math.max(min, Math.min(max, value)),
        validVideoEffect: () => true,
      },
      "./video-trim.js": { videoTimeLabel },
      "lucide-react": { Focus: "icon", Shield: "icon", Pencil: "icon" },
    },
  });
  const effect = { id: "mask-1", kind: "mask", start: 1.5, end: 4, x: 0.1, y: 0.1, width: 0.4, height: 0.4 };
  const component = harness.mount("VideoEffectTracks", {
    effects: [effect], duration: 10, selectedId: null, disabled: false,
    onSelect() {}, onChange() {}, onSeek() {},
  });
  const tree = component.render();
  const sliders = nodes(tree).filter((node) => node?.props?.role === "slider");
  assert.deepEqual(sliders.map((node) => node.props["aria-valuetext"]), [videoTimeLabel(1.5), videoTimeLabel(4)]);
  assert.ok(sliders.every((node) => node.props["aria-orientation"] === "horizontal"));
  const event = { key: "ArrowRight", shiftKey: false, preventDefault() {}, stopPropagation() { this.stopped = true; } };
  sliders[0].props.onKeyDown(event);
  assert.equal(event.stopped, true);
  component.unmount();
});
