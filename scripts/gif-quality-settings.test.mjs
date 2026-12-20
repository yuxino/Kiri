import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, deferred, nodes, settleRequests } from "./helpers/library-render-harness.mjs";

const source = `import React from "react";\n${readFileSync(new URL("../src/settings/GifQualityRow.tsx", import.meta.url), "utf8")}`;
const environment = { modules: { "../components/ChoiceSelect": { ChoiceSelect: "choice-select" } } };
const select = (tree) => nodes(tree).find((node) => node?.type === "choice-select");

test("GIF quality loads the saved level and commits only after native success", async () => {
  const saved = deferred();
  const calls = [];
  const harness = createLibraryHarness({
    getGifQuality: async () => "high",
    setGifQuality: (value) => { calls.push(value); return saved.promise; },
  }, source, environment);
  const row = harness.mount("GifQualityRow", {});
  assert.equal(select(row.render()).props.disabled, true);
  await settleRequests();
  let tree = row.render();
  assert.equal(select(tree).props.value, "high");
  assert.deepEqual(select(tree).props.options.map((option) => option.value), ["high", "medium", "low"]);
  assert.deepEqual(select(tree).props.options.map((option) => option.description),
    ["12 fps · 720 px long edge", "10 fps · 540 px long edge", "8 fps · 360 px long edge"]);
  assert.ok(nodes(tree).includes("GIF quality"));
  assert.ok(nodes(tree).includes("Lower quality makes smaller GIFs for recordings and conversions."));
  select(tree).props.onChange("low"); select(tree).props.onChange("medium");
  assert.deepEqual(calls, ["low"], "the same interaction cannot dispatch twice");
  tree = row.render();
  assert.equal(select(tree).props.value, "high", "the saved level stays until the write succeeds");
  assert.equal(select(tree).props.disabled, true);
  saved.resolve("low"); await settleRequests();
  tree = row.render();
  assert.equal(select(tree).props.value, "low");
  assert.equal(select(tree).props.disabled, false);
  assert.equal(tree.props.className, "kiri-settings-card kiri-gif-quality-row");
  row.unmount();
});

test("reopening settings reads the saved level and re-selecting it writes nothing", async () => {
  const calls = [];
  const harness = createLibraryHarness({
    getGifQuality: async () => "medium",
    setGifQuality: async (value) => { calls.push(value); return value; },
  }, source, environment);
  const row = harness.mount("GifQualityRow", {});
  row.render(); await settleRequests();
  const control = select(row.render());
  assert.equal(control.props.value, "medium");
  control.props.onChange("medium"); await settleRequests();
  assert.deepEqual(calls, []);
  row.unmount();
});

test("a failed change keeps the saved level and presents an error", async () => {
  const harness = createLibraryHarness({
    getGifQuality: async () => "medium",
    setGifQuality: async () => { throw new Error("write failure"); },
  }, source, environment);
  const row = harness.mount("GifQualityRow", {});
  row.render(); await settleRequests();
  select(row.render()).props.onChange("low"); await settleRequests();
  const tree = row.render();
  assert.equal(select(tree).props.value, "medium");
  assert.equal(select(tree).props.disabled, false);
  assert.ok(nodes(tree).includes("Couldn't save the GIF quality."));
  row.unmount();
});

test("load failure offers retry without guessing a writable preference", async () => {
  let calls = 0;
  const harness = createLibraryHarness({ getGifQuality: async () => {
    if (++calls === 1) throw new Error("IPC unavailable");
    return "low";
  } }, source, environment);
  const row = harness.mount("GifQualityRow", {});
  row.render(); await settleRequests();
  const tree = row.render();
  assert.equal(select(tree), undefined);
  assert.ok(nodes(tree).includes("Couldn't load the GIF quality."));
  const retry = nodes(tree).find((node) => node?.type === "button" && nodes(node).includes("Retry"));
  retry.props.onClick(); await settleRequests();
  assert.equal(select(row.render()).props.value, "low");
  row.unmount();
});

test("a stale initial read cannot replace the newest level in Strict Mode", async () => {
  const old = deferred(), latest = deferred();
  let reads = 0;
  const harness = createLibraryHarness({
    getGifQuality: () => ++reads === 1 ? old.promise : latest.promise,
  }, source, { ...environment, strictEffects: true });
  const row = harness.mount("GifQualityRow", {});
  row.render();
  latest.resolve("low"); await settleRequests();
  assert.equal(select(row.render()).props.value, "low");
  old.resolve("high"); await settleRequests();
  assert.equal(select(row.render()).props.value, "low");
  row.unmount();
});

test("every GIF quality string is translated in all eighteen dictionaries", () => {
  const strings = [
    "GIF quality", "Lower quality makes smaller GIFs for recordings and conversions.",
    "High quality", "Medium quality", "Low quality",
    "12 fps · 720 px long edge", "10 fps · 540 px long edge", "8 fps · 360 px long edge",
    "Couldn't load the GIF quality.", "Couldn't save the GIF quality.", "Retry",
  ];
  const directory = new URL("../src/i18n/", import.meta.url);
  const languages = readdirSync(directory).filter((file) => file.endsWith(".json")).map((file) => file.slice(0, -5));
  assert.equal(languages.length, 18);
  for (const language of languages) {
    const dictionary = JSON.parse(readFileSync(new URL(`${language}.json`, directory), "utf8"));
    for (const string of strings) {
      assert.ok(typeof dictionary[string] === "string" && dictionary[string].trim(), `${language}: ${string}`);
    }
  }
});
