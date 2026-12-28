import { test } from "node:test";
import assert from "node:assert/strict";
import { fieldStepOf, flashElement, revealFormField } from "../../src/lib/formReveal.js";

test("fieldStepOf：agent 进入第 1 步，其余字段第 0 步", () => {
  assert.equal(fieldStepOf("agent"), 1);
  for (const f of ["title", "category", "goal", "acceptance"]) {
    assert.equal(fieldStepOf(f), 0);
  }
  assert.equal(fieldStepOf("unknown"), 0);
});

test("flashElement：空元素不处理；触发后加类，定时器回调移除类", () => {
  flashElement(null);
  const classes = new Set();
  let timerCb = null;
  const realSetTimeout = globalThis.setTimeout;
  const realClearTimeout = globalThis.clearTimeout;
  globalThis.setTimeout = (cb) => {
    timerCb = cb;
    return 0;
  };
  globalThis.clearTimeout = () => {};
  try {
    const el = {
      classList: { remove: (c) => classes.delete(c), add: (c) => classes.add(c) },
      offsetWidth: 0,
    };
    flashElement(el, "field-attention", 1800);
    assert.ok(classes.has("field-attention"));
    assert.equal(typeof timerCb, "function");
    timerCb();
    assert.ok(!classes.has("field-attention"));
  } finally {
    globalThis.setTimeout = realSetTimeout;
    globalThis.clearTimeout = realClearTimeout;
  }
});

test("revealFormField：空 root / field 返回 false，找不到目标返回 false", () => {
  assert.equal(revealFormField(null, "title"), false);
  assert.equal(revealFormField({ querySelectorAll: () => [] }, null), false);
  const root = { querySelectorAll: () => [] };
  assert.equal(revealFormField(root, "title"), false);
});

test("revealFormField：命中目标后滚动、强调并聚焦控件", () => {
  let scrolled = false;
  let focused = false;
  const realSetTimeout = globalThis.setTimeout;
  const realClearTimeout = globalThis.clearTimeout;
  globalThis.setTimeout = () => 0;
  globalThis.clearTimeout = () => {};
  try {
    const classes = new Set();
    const item = {
      dataset: { taskField: "title" },
      classList: { remove: (c) => classes.delete(c), add: (c) => classes.add(c) },
      scrollIntoView: () => {
        scrolled = true;
      },
      querySelector: () => ({ focus: () => (focused = true) }),
    };
    const root = { querySelectorAll: () => [item] };
    const ok = revealFormField(root, "title");
    assert.equal(ok, true);
    assert.equal(scrolled, true);
    assert.equal(focused, true);
  } finally {
    globalThis.setTimeout = realSetTimeout;
    globalThis.clearTimeout = realClearTimeout;
  }
});
