import { test } from "node:test";
import assert from "node:assert/strict";
import {
  BATCH_OP_META,
  TASK_BATCH_OPS,
  CONTRACT_BATCH_OPS,
  singleAvailability,
  batchAvailability,
  assembleGroups,
} from "../../src/lib/taskCommands.js";

const AGENTS = [{ id: "a1", display: "Alpha", exists: true, ok: true }];
const ctx = { agents: AGENTS, isBusy: () => false };

test("BATCH_OP_META / 批量操作清单结构完整", () => {
  assert.ok(BATCH_OP_META.dispatch.label);
  assert.ok(BATCH_OP_META.delete.danger);
  assert.ok(TASK_BATCH_OPS.includes("dispatch"));
  assert.ok(CONTRACT_BATCH_OPS.includes("redispatch"));
});

test("singleAvailability（task）：草稿可派发，执行中可取消", () => {
  const draft = singleAvailability("task", { status: "draft", agent: "a1" }, ctx);
  assert.equal(draft.open.show, true);
  assert.equal(draft.dispatch.ok, true);
  assert.equal(draft.edit.ok, true);

  const running = singleAvailability("task", { status: "running", agent: "a1", archived: false }, ctx);
  assert.equal(running.cancel.show, true);
  assert.equal(running.cancel.ok, true);
  assert.equal(running.archive.ok, false);
  assert.match(running.archive.reason, /执行中/);
});

test("singleAvailability（task）：review 有分支可合并 / 提交，活动记录按 session_id", () => {
  const review = singleAvailability(
    "task",
    { status: "review", agent: "a1", branch: "feat/x", session_id: "s-1" },
    ctx
  );
  assert.equal(review.merge.show, true);
  assert.equal(review.merge.ok, true);
  assert.equal(review.commit.ok, true);
  assert.equal(review.activity.ok, true);
  assert.equal(review.copyBranch.show, true);

  const noSession = singleAvailability("task", { status: "review", agent: "a1" }, ctx);
  assert.equal(noSession.activity.ok, false);
  assert.match(noSession.activity.reason, /会话记录/);
});

test("singleAvailability（task）：完成标记按状态判断", () => {
  const review = singleAvailability("task", { status: "review", agent: "a1" }, ctx);
  assert.equal(review.complete.ok, true);
  const merged = singleAvailability("task", { status: "merged", agent: "a1" }, ctx);
  assert.equal(merged.complete.show, false);
  assert.equal(merged.complete.ok, true);
});

test("singleAvailability（contract）：仅草稿可派发，失败 / 终止可重新派发", () => {
  const draft = singleAvailability("contract", { status: "draft", agent: "a1" }, ctx);
  assert.equal(draft.dispatch.show, true);
  assert.equal(draft.dispatch.ok, true);

  const failed = singleAvailability("contract", { status: "failed" }, ctx);
  assert.equal(failed.redispatch.show, true);
  assert.equal(failed.redispatch.ok, true);

  const review = singleAvailability("contract", { status: "review", branch: "b" }, ctx);
  assert.equal(review.merge.ok, true);
  assert.equal(review.commit.ok, true);
});

test("batchAvailability：派发 / 重新派发 / 取消 资格判断", () => {
  assert.equal(batchAvailability("task", "dispatch", { status: "review", agent: "a1" }, ctx).ok, true);
  assert.equal(batchAvailability("contract", "dispatch", { status: "review", agent: "a1" }, ctx).ok, false);
  assert.equal(batchAvailability("contract", "dispatch", { status: "draft", agent: "a1" }, ctx).ok, true);
  assert.equal(batchAvailability("task", "redispatch", { status: "review" }, ctx).ok, false);
  assert.equal(batchAvailability("task", "redispatch", { status: "failed" }, ctx).ok, true);
  assert.equal(batchAvailability("contract", "redispatch", { status: "terminated" }, ctx).ok, true);
  assert.equal(batchAvailability("task", "cancel", { status: "running" }, ctx).ok, true);
  assert.equal(batchAvailability("task", "cancel", { status: "review" }, ctx).ok, false);
});

test("batchAvailability：合并 / 提交需 review 且有分支", () => {
  assert.equal(batchAvailability("task", "merge", { status: "review", branch: "b" }, ctx).ok, true);
  assert.equal(batchAvailability("task", "merge", { status: "review" }, ctx).ok, false);
  assert.equal(batchAvailability("task", "merge", { status: "running", branch: "b" }, ctx).ok, false);
  assert.equal(batchAvailability("task", "commit", { status: "review", branch: "b" }, ctx).ok, true);
  assert.equal(batchAvailability("task", "commit", { status: "review" }, ctx).ok, false);
});

test("batchAvailability：完成 / 预设 / 归档 / 取消归档 / 删除", () => {
  assert.equal(batchAvailability("task", "complete", { status: "review" }, ctx).ok, true);
  assert.equal(batchAvailability("task", "complete", { status: "merged" }, ctx).ok, false);
  const preset = batchAvailability("task", "preset", { permission_preset: "auto" }, ctx, "auto");
  assert.equal(preset.ok, false);
  assert.match(preset.reason, /已是/);
  assert.equal(batchAvailability("task", "preset", {}, ctx, "auto").ok, true);

  assert.equal(batchAvailability("task", "archive", { archived: true }, ctx).ok, false);
  assert.equal(batchAvailability("task", "archive", { status: "running" }, ctx).ok, false);
  assert.equal(batchAvailability("task", "archive", {}, ctx).ok, true);
  assert.equal(batchAvailability("task", "unarchive", { archived: false }, ctx).ok, false);
  assert.equal(batchAvailability("task", "unarchive", { archived: true }, ctx).ok, true);
  assert.equal(batchAvailability("task", "delete", {}, ctx).ok, true);
  assert.equal(batchAvailability("task", "unknown-op", {}, ctx).ok, false);
});

test("assembleGroups：滤空组，非首组首项带分隔线", () => {
  const out = assembleGroups([
    [{ label: "A" }, { label: "B" }],
    [],
    [{ label: "C", dividerBefore: false }],
  ]);
  assert.equal(out.length, 3);
  assert.equal(out[0].dividerBefore, false);
  assert.equal(out[1].dividerBefore, false);
  assert.equal(out[2].dividerBefore, true);
});
