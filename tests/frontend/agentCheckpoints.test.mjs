import { test } from "node:test";
import assert from "node:assert/strict";
import {
  CHECKPOINT_TONE,
  checkpointIcon,
  checkpointStatusText,
  FIXABLE_ACTIONS,
  checkpointFix,
  normalizeCheckpoints,
} from "../../src/lib/agentCheckpoints.js";

test("checkpointIcon：pass / fail / 其他分别返回对应图标", () => {
  assert.equal(checkpointIcon("pass"), "check_circle");
  assert.equal(checkpointIcon("fail"), "cancel");
  assert.equal(checkpointIcon("unknown"), "help");
  assert.equal(checkpointIcon("weird"), "help");
});

test("checkpointStatusText：通过 / 未通过 / 兜底暂无记录", () => {
  assert.equal(checkpointStatusText("pass"), "已通过");
  assert.equal(checkpointStatusText("fail"), "未通过");
  assert.equal(checkpointStatusText("unknown"), "暂无记录");
  assert.equal(checkpointStatusText(null), "暂无记录");
});

test("FIXABLE_ACTIONS 覆盖可触发修复的动作", () => {
  for (const a of ["rescan", "check", "models", "task"]) {
    assert.equal(FIXABLE_ACTIONS.has(a), true);
  }
  assert.equal(FIXABLE_ACTIONS.has("install"), false);
  assert.equal(FIXABLE_ACTIONS.has("none"), false);
});

test("checkpointFix：可修复动作返回归一化结果，不可修复返回 null", () => {
  assert.deepEqual(checkpointFix({ fix: { label: "重新自检", action: "check" } }), {
    label: "重新自检",
    action: "check",
  });
  assert.deepEqual(checkpointFix({ fix: { action: "rescan" } }), { label: "修复", action: "rescan" });
  assert.equal(checkpointFix({ fix: { action: "install" } }), null);
  assert.equal(checkpointFix({ fix: { action: "none" } }), null);
  assert.equal(checkpointFix({}), null);
  assert.equal(checkpointFix(null), null);
});

test("normalizeCheckpoints：非数组返回 []，非法状态归 unknown，缺字段补默认值", () => {
  assert.deepEqual(normalizeCheckpoints(null), []);
  assert.deepEqual(normalizeCheckpoints("x"), []);
  const list = normalizeCheckpoints([
    { id: "cp-1", label: "CLI", status: "pass", detail: "ok", fix: { label: "重扫", action: "rescan" } },
    { id: "cp-2", status: "weird" },
    null,
  ]);
  assert.equal(list.length, 3);
  assert.equal(list[0].status, "pass");
  assert.equal(list[0].label, "CLI");
  assert.equal(list[1].status, "unknown");
  assert.equal(list[1].id, "cp-2");
  assert.equal(list[1].detail, "");
  assert.deepEqual(list[1].fix, { label: "", action: "none" });
  assert.equal(list[2].id, "");
  assert.equal(CHECKPOINT_TONE.pass, "ok");
});
