import { test } from "node:test";
import assert from "node:assert/strict";
import {
  CATEGORY_ICONS,
  taskDisplayTitle,
  splitAcceptanceLines,
  parseAcceptance,
  taskStepsFor,
  taskStepValidOf,
  taskStepMissingOf,
  buildDraftTask,
} from "../../src/lib/taskDraft.js";

test("CATEGORY_ICONS 覆盖全部类别", () => {
  assert.ok(CATEGORY_ICONS["修复"]);
  assert.ok(CATEGORY_ICONS["询问"]);
  assert.equal(Object.keys(CATEGORY_ICONS).length, 7);
});

test("taskDisplayTitle：优先标题，未命名时回退 分类#id，再回退未命名任务", () => {
  assert.equal(taskDisplayTitle({ title: "修复登录" }), "修复登录");
  assert.equal(taskDisplayTitle({ title: "未命名任务", id: "t-1", category: "修复" }), "修复#t-1");
  assert.equal(taskDisplayTitle({ id: "t-1" }), "任务#t-1");
  assert.equal(taskDisplayTitle({}), "未命名任务");
});

test("splitAcceptanceLines：去符号 / 编号 / 引号 / 尾逗号，跳过代码块行", () => {
  const text = [
    "- 第一条",
    "• 第二条",
    "(1) 第三条",
    "2. 第四条",
    "3、第五条",
    "一、第六条",
    `"第七条",`,
    "```",
    "",
  ].join("\n");
  assert.deepEqual(splitAcceptanceLines(text), [
    "第一条",
    "第二条",
    "第三条",
    "第四条",
    "第五条",
    "第六条",
    "第七条",
  ]);
});

test("parseAcceptance：沿用旧条目 done / note，新条目未完成", () => {
  const prev = [{ text: "旧条目", done: true, note: "已复核" }];
  const items = parseAcceptance("旧条目\n新条目", prev);
  assert.equal(items[0].done, true);
  assert.equal(items[0].note, "已复核");
  assert.equal(items[1].done, false);
  assert.equal("note" in items[1], false);
});

test("taskStepsFor：询问两步，普通任务三步（含板块）", () => {
  assert.equal(taskStepsFor(true).length, 2);
  assert.equal(taskStepsFor(false).length, 3);
  assert.equal(taskStepsFor(false).map((s) => s.id).includes("sector"), true);
});

test("taskStepValidOf：第 0 步需分类或标题 + 说明，第 1 步需 Agent", () => {
  assert.equal(taskStepValidOf({ category: "修复", goal: "x" }, 0), true);
  assert.equal(taskStepValidOf({ title: "t", goal: "x" }, 0), true);
  assert.equal(taskStepValidOf({ goal: "x" }, 0), false);
  assert.equal(taskStepValidOf({ category: "修复" }, 0), false);
  assert.equal(taskStepValidOf({ agent: "a1" }, 1), true);
  assert.equal(taskStepValidOf({}, 1), false);
  assert.equal(taskStepValidOf(null, 0), false);
  assert.equal(taskStepValidOf({}, 2), true);
});

test("taskStepMissingOf：返回缺项提示", () => {
  assert.match(taskStepMissingOf({}, 0), /分类或标题/);
  assert.match(taskStepMissingOf({ category: "修复" }, 0), /任务说明/);
  assert.equal(taskStepMissingOf({ category: "修复", goal: "x" }, 0), "");
  assert.match(taskStepMissingOf({}, 1), /选择 Agent/);
  assert.equal(taskStepMissingOf({ agent: "a1" }, 1), "");
  assert.equal(taskStepMissingOf({}, 2), "");
});

test("buildDraftTask：普通 fixed 任务落盘字段归一", () => {
  const draft = buildDraftTask({
    id: "t-1",
    category: "修复",
    title: " 修登录 ",
    goal: " 登录失败 ",
    acceptanceText: "- 验收一",
    acceptanceMode: "ai",
    agent: "a1",
    sectors: ["s1"],
    refs: ["t-2"],
  });
  assert.equal(draft.id, "t-1");
  assert.equal(draft.category, "修复");
  assert.equal(draft.title, "修登录");
  assert.equal(draft.goal, "登录失败");
  assert.deepEqual(draft.acceptance, [{ text: "验收一", done: false }]);
  assert.equal(draft.acceptance_mode, "ai");
  assert.equal(draft.agent, "a1");
  assert.deepEqual(draft.sectors, ["s1"]);
  assert.equal(draft.sector, "s1");
  assert.deepEqual(draft.refs, ["t-2"]);
  assert.equal(draft.status, "draft");
});

test("buildDraftTask：询问类强制 fixed 且不带板块", () => {
  const draft = buildDraftTask({
    category: "询问",
    goal: "问题",
    agent: "a1",
    sectorMode: "agent",
    sectors: ["s1"],
  });
  assert.equal(draft.sector_mode, "fixed");
  assert.deepEqual(draft.sectors, []);
  assert.equal(draft.sector, null);
});

test("buildDraftTask：manual 验收模式透传，编辑态合并 base", () => {
  const base = { status: "review", acceptance: [{ text: "旧", done: true }] };
  const draft = buildDraftTask(
    { _mode: "edit", _base: base, goal: "新目标", agent: "a1", acceptanceText: "旧" },
    { prevAcceptance: base.acceptance }
  );
  assert.equal(draft.status, "review");
  assert.equal(draft.acceptance[0].done, true);
  assert.equal(draft.goal, "新目标");
});

test("buildDraftTask：thoughtLevel 取 thoughtInfo 结果，缺省为 null", () => {
  const withInfo = buildDraftTask(
    { goal: "x", agent: "a1", thoughtLevel: "deep" },
    { thoughtInfo: () => ({ id: "tc-9" }) }
  );
  assert.equal(withInfo.thought_config_id, "tc-9");
  assert.equal(withInfo.thought_level, "deep");
  const plain = buildDraftTask({ goal: "x", agent: "a1", thoughtLevel: "deep", thoughtConfigId: "tc-3" });
  assert.equal(plain.thought_config_id, "tc-3");
  const none = buildDraftTask({ goal: "x", agent: "a1" });
  assert.equal(none.thought_config_id, null);
  assert.equal(none.thought_level, null);
});
