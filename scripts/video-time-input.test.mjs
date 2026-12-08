import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, nodes } from "./helpers/library-render-harness.mjs";

const source = `import React from "react";\n${readFileSync(new URL("../src/windows/VideoTimeInput.tsx", import.meta.url), "utf8")}`;

function mount(value, onCommit) {
  const component = createLibraryHarness({}, source).mount("VideoTimeInput", { value, onCommit });
  const input = () => nodes(component.render()).find((node) => node?.type === "input");
  return { component, input };
}

test("Enter commits an edited time and Escape discards it before blur", () => {
  const committed = [];
  const ui = mount(1.25, (value) => committed.push(value));
  let field = ui.input();
  assert.equal(field.props.value, "1.25");
  field.props.onFocus();
  field.props.onChange({ target: { value: "9" } });
  field = ui.input();
  field.props.onKeyDown({
    key: "Enter",
    preventDefault() {},
    currentTarget: { blur() { field.props.onBlur(); } },
  });
  assert.deepEqual(committed, [9]);
  assert.equal(ui.input().props.value, "1.25");

  field = ui.input();
  field.props.onFocus();
  field.props.onChange({ target: { value: "4" } });
  field = ui.input();
  const escape = {
    key: "Escape",
    stopped: false,
    preventDefault() {},
    stopPropagation() { this.stopped = true; },
    currentTarget: { blur() { field.props.onBlur(); } },
  };
  field.props.onKeyDown(escape);
  assert.equal(escape.stopped, true);
  assert.deepEqual(committed, [9]);
  field = ui.input();
  assert.equal(field.props.value, "1.25");
  field.props.onBlur();
  assert.deepEqual(committed, [9], "leaving the restored field must not commit the discarded draft");
});

test("Escape returns a focused time field to the latest value instead of the typed draft", () => {
  const committed = [];
  const ui = mount(1, (value) => committed.push(value));
  let field = ui.input();
  field.props.onFocus();
  field.props.onChange({ target: { value: "3" } });
  ui.component.render({ value: 8, onCommit: (value) => committed.push(value) });
  field = ui.input();
  assert.equal(field.props.value, "3", "playback must not replace an in-progress edit");
  field.props.onKeyDown({
    key: "Escape",
    preventDefault() {},
    stopPropagation() {},
    currentTarget: { blur() { field.props.onBlur(); } },
  });
  assert.deepEqual(committed, []);
  assert.equal(ui.input().props.value, "8");
});
