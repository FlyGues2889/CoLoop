import { test } from "node:test";
import assert from "node:assert/strict";
import {
  SETTLEMENT_STATES,
  SETTLEMENT_LABELS,
  CANCEL_NOTICE,
  settlementOf,
  settlementState,
  settlementLabel,
  settlementTone,
  settlementIcon,
  isUnsettled,
  settlementCountsText,
  settlementCopy,
  settlementItemLabel,
  settlementRetryable,
  settlementConfirmable,
} from "../../src/lib/settlement.js";

test("SETTLEMENT_STATES 覆盖四种收尾状态", () => {
  assert.deepEqual(SETTLEMENT_STATES, ["complete", "partial", "interrupted", "uncertain"]);
});

test("settlementOf：空值 / 非对象 / 非对象 settlement 返回 null", () => {
  assert.equal(settlementOf(null), null);
  assert.equal(settlementOf(undefined), null);
  assert.equal(settlementOf({ settlement: "x" }), null);
  assert.deepEqual(settlementOf({ settlement: { state: "complete" } }), { state: "complete" });
});

test("settlementState：合法状态透传，非法 / 缺失归为 ''", () => {
  assert.equal(settlementState({ settlement: { state: "complete" } }), "complete");
  assert.equal(settlementState({ settlement: { state: "weird" } }), "");
  assert.equal(settlementState({}), "");
});

test("settlementLabel / Tone / Icon：按状态取文案与配色", () => {
  for (const state of SETTLEMENT_STATES) {
    const t = { settlement: { state } };
    assert.equal(settlementLabel(t), SETTLEMENT_LABELS[state]);
    assert.ok(settlementTone(t));
    assert.ok(settlementIcon(t));
  }
  assert.equal(settlementLabel({}), "");
  assert.equal(settlementTone({}), "neutral");
  assert.equal(settlementIcon({}), "");
});

test("isUnsettled：complete 已收尾，其余未收尾，空状态不算未收尾", () => {
  assert.equal(isUnsettled({ settlement: { state: "complete" } }), false);
  for (const s of ["partial", "interrupted", "uncertain"]) {
    assert.equal(isUnsettled({ settlement: { state: s } }), true);
  }
  assert.equal(isUnsettled({}), false);
});

test("settlementCountsText：按完成 / 失败 / 中断 / 不明 / 待处理拼接，缺项为空", () => {
  assert.equal(settlementCountsText({}), "");
  const t = { settlement: { done: 1, failed: 2, interrupted: 1, uncertain: 1, pending: 3 } };
  assert.equal(settlementCountsText(t), "完成 1 · 失败 2 · 中断 1 · 不明 1 · 待处理 3");
  assert.equal(settlementCountsText({ settlement: { done: 1 } }), "完成 1");
});

test("settlementCopy：标题 + 计数 + 取消说明，无计数时也带取消说明", () => {
  const full = settlementCopy({ settlement: { state: "partial", done: 1, failed: 1 } });
  assert.match(full, /部分完成：有步骤失败/);
  assert.match(full, /完成 1 · 失败 1/);
  assert.ok(full.includes(CANCEL_NOTICE));
  assert.equal(settlementCopy({}), "");
  const plain = settlementCopy({ settlement: { state: "complete" } });
  assert.equal(plain, `${SETTLEMENT_LABELS.complete}\n${CANCEL_NOTICE}`);
});

test("settlementItemLabel：已知种类返回中文名，未知回退自身，空值回退收尾", () => {
  assert.equal(settlementItemLabel("sync_main"), "同步主分支");
  assert.equal(settlementItemLabel("unknown_kind"), "unknown_kind");
  assert.equal(settlementItemLabel(""), "收尾");
});

test("settlementRetryable / settlementConfirmable：取布尔标记", () => {
  assert.equal(settlementRetryable({ settlement: { retryable: true } }), true);
  assert.equal(settlementRetryable({}), false);
  assert.equal(settlementConfirmable({ settlement: { confirmable: true } }), true);
  assert.equal(settlementConfirmable({}), false);
});
