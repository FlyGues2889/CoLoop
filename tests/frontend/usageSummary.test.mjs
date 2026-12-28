import { test } from "node:test";
import assert from "node:assert/strict";
import {
  USAGE_PLACEHOLDER,
  USAGE_UNKNOWN_AGENT,
  tsToMs,
  parseUsagePayload,
  extractSessionUsage,
  buildUsageSummary,
  formatTokens,
  formatCostAmount,
  formatCost,
  formatUsageDuration,
} from "../../src/lib/usageSummary.js";

test("tsToMs：毫秒 / 秒时间戳 / 字符串 / ISO 兼容，非法返回 null", () => {
  assert.equal(tsToMs(1700000000000), 1700000000000);
  assert.equal(tsToMs(1700000000), 1700000000000);
  assert.equal(tsToMs("1700000000"), 1700000000000);
  const iso = tsToMs("2026-12-28 10:00:00");
  assert.ok(iso > 0);
  assert.equal(tsToMs(""), null);
  assert.equal(tsToMs("not-a-date"), null);
  assert.equal(tsToMs(null), null);
});

test("parseUsagePayload：非用量事件返回 null", () => {
  assert.equal(parseUsagePayload(null), null);
  assert.equal(parseUsagePayload("not json"), null);
  assert.equal(parseUsagePayload({ sessionUpdate: "message" }), null);
});

test("parseUsagePayload：tokens / cost / model / duration 多字段兼容", () => {
  const p = parseUsagePayload({
    sessionUpdate: "usage_update",
    used: 120,
    cost: { amount: 0.5, currency: "USD" },
    model: "gpt-x",
    duration_ms: 3000,
  });
  assert.equal(p.tokens, 120);
  assert.deepEqual(p.cost, { amount: 0.5, currency: "USD" });
  assert.equal(p.model, "gpt-x");
  assert.equal(p.durationMs, 3000);

  const num = parseUsagePayload({ tokensUsed: 80, cost: 1.2, currency: "CNY", duration_s: 2 });
  assert.equal(num.tokens, 80);
  assert.deepEqual(num.cost, { amount: 1.2, currency: "CNY" });
  assert.equal(num.durationMs, 2000);

  assert.equal(parseUsagePayload({ used: -5 }).tokens, null);
  assert.equal(parseUsagePayload({ used: "abc" }).tokens, null);
});

test("extractSessionUsage：识别用量事件并按载荷去重", () => {
  const events = [
    { kind: "usage_update", ts: 1700000000001, payload: { used: 10 } },
    { kind: "usage", ts: 1700000000002, payload: { used: 20 } },
    { kind: "usage_update", ts: 1700000000003, payload: { used: 10 } },
    { kind: "turn", payload: { used: 99 } },
  ];
  const res = extractSessionUsage({ session_id: "s-1", agent: "opencode" }, events);
  assert.equal(res.sessionId, "s-1");
  assert.equal(res.agent, "opencode");
  assert.equal(res.usageEvents, 2);
  assert.equal(res.replaySkipped, 1);
  assert.equal(res.items.length, 2);
  assert.equal(res.items[0].tokens, 10);
});

test("buildUsageSummary：按 Agent / 模型 / 任务汇总并关联任务", () => {
  const sessionUsages = [
    {
      sessionId: "s-1",
      agent: "opencode",
      replaySkipped: 1,
      items: [
        { tsMs: 1700000000001, tokens: 100, cost: { amount: 0.2, currency: "CNY" }, model: "M-X", durationMs: 1000 },
        { tsMs: 1700000000002, tokens: 200, cost: { amount: 0.3, currency: "CNY" }, model: "M-X", durationMs: 2000 },
      ],
    },
    {
      sessionId: "s-2",
      agent: "",
      items: [{ tsMs: null, tokens: null, cost: null, model: "", durationMs: null }],
    },
  ];
  const summary = buildUsageSummary(sessionUsages, {
    tasks: [{ id: "t-1", session_id: "s-1", title: "修登录" }],
  });

  assert.equal(summary.totals.events, 3);
  assert.equal(summary.totals.sessions, 2);
  assert.equal(summary.totals.replaySkipped, 1);

  const agentRow = summary.agent.find((r) => r.key === "opencode");
  assert.equal(agentRow.label, "OpenCode");
  assert.equal(agentRow.tokens, 300);
  assert.equal(agentRow.sessions, 1);
  assert.equal(agentRow.durationMs, 3000);

  const modelRow = summary.model.find((r) => r.label === "M-X");
  assert.equal(modelRow.tokens, 300);

  const linked = summary.task.find((r) => r.key === "t-1");
  assert.equal(linked.label, "修登录");
  const unlinked = summary.task.find((r) => r.key === "__unlinked__");
  assert.ok(unlinked);
  assert.equal(unlinked.tokens, null);
});

test("formatTokens：空值占位，千 / 万 / 亿简写", () => {
  assert.equal(formatTokens(null), USAGE_PLACEHOLDER);
  assert.equal(formatTokens(999), "999");
  assert.equal(formatTokens(1500), "1.5k");
  assert.equal(formatTokens(12000), "1.2w");
  assert.equal(formatTokens(2_0000_0000), "2亿");
});

test("formatCostAmount：占位 / 0 / 小于 1 / 两位小数 / 简写", () => {
  assert.equal(formatCostAmount(null), USAGE_PLACEHOLDER);
  assert.equal(formatCostAmount(0), "0");
  assert.equal(formatCostAmount(0.5), "0.5");
  assert.equal(formatCostAmount(0.0005), "0.0005");
  assert.equal(formatCostAmount(1.234), "1.23");
  assert.equal(formatCostAmount(1500), "1.5k");
});

test("formatCost：多币种拼接，空数组占位", () => {
  assert.equal(formatCost([]), USAGE_PLACEHOLDER);
  assert.equal(formatCost([{ amount: 1.5, currency: "CNY" }]), "1.5 CNY");
  assert.equal(
    formatCost([{ amount: 1, currency: "CNY" }, { amount: 2, currency: "USD" }]),
    "1 CNY + 2 USD"
  );
});

test("formatUsageDuration：占位 / 秒 / 分 / 时", () => {
  assert.equal(formatUsageDuration(null), USAGE_PLACEHOLDER);
  assert.equal(formatUsageDuration(3000), "3 秒");
  assert.equal(formatUsageDuration(90000), "1 分 30 秒");
  assert.equal(formatUsageDuration(3700000), "1 时 1 分");
  assert.equal(formatUsageDuration(-1), USAGE_PLACEHOLDER);
});
