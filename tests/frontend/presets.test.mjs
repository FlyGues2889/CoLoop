import { test } from "node:test";
import assert from "node:assert/strict";
import {
  PERMISSION_PRESETS,
  presetLabel,
  presetHint,
  isKnownPreset,
  presetHighlighted,
} from "../../src/lib/presets.js";

test("预设四档齐全", () => {
  assert.equal(PERMISSION_PRESETS.length, 4);
  assert.deepEqual(PERMISSION_PRESETS.map((p) => p.id), ["supervised", "accept_edits", "auto", "full"]);
});

test("presetLabel：已知返回标签，未知回退受监督", () => {
  assert.equal(presetLabel("auto"), "自动");
  assert.equal(presetLabel("zz"), "受监督");
  assert.equal(presetLabel(""), "受监督");
});

test("presetHint：已知返回提示，未知为空串", () => {
  assert.ok(presetHint("full").length > 0);
  assert.equal(presetHint("zz"), "");
});

test("isKnownPreset：识别已知 / 未知预设", () => {
  assert.equal(isKnownPreset("supervised"), true);
  assert.equal(isKnownPreset("full"), true);
  assert.equal(isKnownPreset("zz"), false);
});

test("presetHighlighted：非受监督且已知才高亮", () => {
  assert.equal(presetHighlighted("supervised"), false);
  assert.equal(presetHighlighted("auto"), true);
  assert.equal(presetHighlighted("zz"), false);
});
