import { test } from "node:test";
import assert from "node:assert/strict";
import {
  PALETTE_GROUPS,
  PALETTE_GROUP_ORDER,
  normalizeQuery,
  commandMatches,
  filterCommands,
  groupCommands,
  moveIndex,
} from "../../src/lib/commandPalette.js";

test("normalizeQuery：去空白并转小写", () => {
  assert.equal(normalizeQuery("  Tasks "), "tasks");
  assert.equal(normalizeQuery(null), "");
  assert.equal(normalizeQuery(undefined), "");
});

test("commandMatches：空查询全命中；多词全部包含才算命中；标签 / 提示 / 关键词均可匹配", () => {
  const cmd = { label: "任务列表", hint: "打开任务", keywords: "tasks 任务 列表" };
  assert.equal(commandMatches(cmd, ""), true);
  assert.equal(commandMatches(cmd, "任务"), true);
  assert.equal(commandMatches(cmd, "tasks"), true);
  assert.equal(commandMatches(cmd, "打开"), true);
  assert.equal(commandMatches(cmd, "任务 列表"), true);
  assert.equal(commandMatches(cmd, "任务 分支"), false);
  assert.equal(commandMatches(cmd, "TASKS"), true);
});

test("filterCommands：保留原始顺序过滤", () => {
  const commands = [
    { label: "任务", group: "view" },
    { label: "分支", group: "view" },
    { label: "派发", group: "action" },
  ];
  const out = filterCommands(commands, "任务");
  assert.deepEqual(out, [commands[0]]);
  assert.equal(filterCommands(commands, "不存在").length, 0);
});

test("groupCommands：按固定顺序分组，startIndex 连续，未知名分组兜底排最后", () => {
  const commands = [
    { label: "派发", group: "action" },
    { label: "地图", group: "view" },
    { label: "自定义", group: "custom" },
    { label: "归档", group: "action" },
  ];
  const groups = groupCommands(commands);
  assert.equal(groups.map((g) => g.group).join(","), "action,view,custom");
  assert.equal(groups[0].startIndex, 0);
  assert.equal(groups[1].startIndex, 2);
  assert.equal(groups[2].startIndex, 3);
  assert.equal(groups[0].title, PALETTE_GROUPS.action);
  assert.equal(groups[2].title, "custom");
});

test("moveIndex：循环移动，count 为 0 返回 -1，越界回绕", () => {
  assert.equal(moveIndex(3, 0, 1), 1);
  assert.equal(moveIndex(3, 2, 1), 0);
  assert.equal(moveIndex(3, 0, -1), 2);
  assert.equal(moveIndex(0, 0, 1), -1);
  assert.equal(moveIndex(3, -1, 1), 0);
});

test("PALETTE_GROUP_ORDER 与固定分组一致", () => {
  assert.deepEqual(PALETTE_GROUP_ORDER, ["action", "view", "project"]);
});
