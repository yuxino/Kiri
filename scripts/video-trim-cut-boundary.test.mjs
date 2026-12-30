import test from "node:test";
import assert from "node:assert/strict";
import { filmstripSlots } from "../src/windows/video-trim.js";

test("a decoded thumbnail exactly on a fractional cut belongs only to the right clip", () => {
  const duration = 2.4, cut = 1.3;
  assert.equal(duration * 6.5 / 12, cut);
  const left = filmstripSlots({start: 0, end: cut}, duration, duration);
  const right = filmstripSlots({start: cut, end: duration}, duration, duration);
  assert.deepEqual([left.includes(6), right.includes(6)], [false, true]);
});
