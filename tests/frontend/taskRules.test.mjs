import { test } from "node:test";
import assert from "node:assert/strict";
import {
  CATEGORIES,
  isInquiryCategory,
  taskCategory,
  normRefs,
  taskRefs,
  taskSectors,
  isUnexecutedTask,
  canMarkComplete,
  agentDisplayName,
  isAgentReady,
  contractOf,
  isContractStale,
  dispatchActionOf,
  canDispatchTask,
  dispatchBlockReason,
  dispatchSectorsText,
} from "../../src/lib/taskRules.js";

const READY_AGENTS = [
  { id: "a1", display: "Alpha", exists: true, ok: true },
  { id: "a2", display: "Beta", exists: true, ok: false },
];

test("CATEGORIES 包含询问等七类", () => {
  assert.equal(CATEGORIES.length, 7);
  assert.ok(CATEGORIES.includes("询问"));
});

test("isInquiryCategory 仅匹配“询问”（去空白）", () => {
  assert.equal(isInquiryCategory("询问"), true);
  assert.equal(isInquiryCategory(" 询问 "), true);
  assert.equal(isInquiryCategory("修复"), false);
  assert.equal(isInquiryCategory(null), false);
});

test("taskCategory 优先取 category，兼容旧标题映射", () => {
  assert.equal(taskCategory({ category: "修复" }), "修复");
  assert.equal(taskCategory({ category: " 优化 ", title: "x" }), "优化");
  assert.equal(taskCategory({ title: "增加功能" }), "新增");
  assert.equal(taskCategory({ title: "删除" }), "删除");
  assert.equal(taskCategory({ title: "不存在的标题" }), "");
  assert.equal(taskCategory({}), "");
});

test("normRefs：字符串 / 数组 / 字符数组归一化", () => {
  assert.deepEqual(normRefs("t-1"), ["t-1"]);
  assert.deepEqual(normRefs(["t-1", "t-2"]), ["t-1", "t-2"]);
  assert.deepEqual(normRefs(["t", "-", "1"]), ["t-1"]);
  assert.deepEqual(normRefs(null), []);
  assert.deepEqual(normRefs(undefined), []);
  assert.deepEqual(normRefs(""), []);
});

test("taskRefs 从任务对象取引用", () => {
  assert.deepEqual(taskRefs({ refs: ["t-1"] }), ["t-1"]);
  assert.deepEqual(taskRefs({}), []);
});

test("taskSectors：sectors 数组优先，回退单个 sector", () => {
  assert.deepEqual(taskSectors({ sectors: ["s1", "s2"] }), ["s1", "s2"]);
  assert.deepEqual(taskSectors({ sector: "s1" }), ["s1"]);
  assert.deepEqual(taskSectors({}), []);
});

test("isUnexecutedTask：空 / draft / awaiting_approval 为未执行", () => {
  assert.equal(isUnexecutedTask({ status: "" }), true);
  assert.equal(isUnexecutedTask({ status: "draft" }), true);
  assert.equal(isUnexecutedTask({ status: "awaiting_approval" }), true);
  assert.equal(isUnexecutedTask({}), true);
  assert.equal(isUnexecutedTask({ status: "running" }), false);
  assert.equal(isUnexecutedTask({ status: "completed" }), false);
});

test("canMarkComplete：草稿 / 执行中 / 已合并 / 已完成不可标记", () => {
  for (const s of ["draft", "merged", "completed", "running"]) {
    assert.equal(canMarkComplete(s), false, s);
  }
  for (const s of ["failed", "review", "terminated", "awaiting_approval"]) {
    assert.equal(canMarkComplete(s), true, s);
  }
});

test("agentDisplayName：命中取 display，依次回退 id 与 —", () => {
  assert.equal(agentDisplayName(READY_AGENTS, "a1"), "Alpha");
  assert.equal(agentDisplayName(READY_AGENTS, "zz"), "zz");
  assert.equal(agentDisplayName(READY_AGENTS, ""), "—");
  assert.equal(agentDisplayName([], undefined), "—");
});

test("isAgentReady：exists 且 ok === true", () => {
  assert.equal(isAgentReady(READY_AGENTS, "a1"), true);
  assert.equal(isAgentReady(READY_AGENTS, "a2"), false);
  assert.equal(isAgentReady(READY_AGENTS, "zz"), false);
});

test("contractOf：按 id 查找，未找到返回 null", () => {
  const contracts = [{ id: "c1", version: 1 }];
  assert.equal(contractOf(contracts, "c1"), contracts[0]);
  assert.equal(contractOf(contracts, "zz"), null);
});

test("isContractStale：契约锁定且版本不一致才过期", () => {
  const contracts = [{ id: "c1", status: "locked", version: 3 }];
  assert.equal(isContractStale({ contract_id: "c1", contract_version: 2 }, contracts), true);
  assert.equal(isContractStale({ contract_id: "c1", contract_version: 3 }, contracts), false);
  const open = [{ id: "c1", status: "open", version: 3 }];
  assert.equal(isContractStale({ contract_id: "c1", contract_version: 2 }, open), false);
  assert.equal(isContractStale({ contract_id: "zz", contract_version: 2 }, contracts), false);
});

test("dispatchActionOf：空任务默认派发动作", () => {
  const a = dispatchActionOf(null);
  assert.equal(a.kind, "dispatch");
  assert.equal(a.label, "派发");
});

test("dispatchActionOf：询问类按 draft / 非 draft 区分派发与重新派发", () => {
  const draft = dispatchActionOf({ category: "询问", status: "draft" });
  assert.equal(draft.kind, "dispatch");
  assert.equal(draft.label, "派发");
  const again = dispatchActionOf({ category: "询问", status: "failed" });
  assert.equal(again.label, "重新派发");
  assert.equal(again.icon, "keyboard_double_arrow_right");
});

test("dispatchActionOf：agent 模式待提案 → propose，有提案 → approve", () => {
  const propose = dispatchActionOf({ sector_mode: "agent", sector_approved: false });
  assert.equal(propose.kind, "propose");
  assert.equal(propose.label, "Agent 评估");
  const approve = dispatchActionOf({
    sector_mode: "agent",
    sector_approved: false,
    proposal: { sectors: ["s1"] },
  });
  assert.equal(approve.kind, "approve");
  assert.equal(approve.label, "批准开工");
});

test("dispatchActionOf：awaiting_approval 未批准 → approve", () => {
  const a = dispatchActionOf({ status: "awaiting_approval", sector_approved: false });
  assert.equal(a.kind, "approve");
});

test("dispatchActionOf：普通任务 draft 派发，其余重新派发", () => {
  const draft = dispatchActionOf({ status: "draft" });
  assert.equal(draft.label, "派发");
  const again = dispatchActionOf({ status: "review" });
  assert.equal(again.label, "重新派发");
});

test("canDispatchTask：空任务 / 执行中 / 忙 / Agent 未就绪 / 终态均不可派发", () => {
  assert.equal(canDispatchTask(null), false);
  assert.equal(canDispatchTask({ status: "running", agent: "a1" }, { agents: READY_AGENTS }), false);
  assert.equal(canDispatchTask({ status: "review", agent: "a1" }, { agents: READY_AGENTS, busy: true }), false);
  assert.equal(canDispatchTask({ status: "review", agent: "a2" }, { agents: READY_AGENTS }), false);
  assert.equal(canDispatchTask({ status: "merged", agent: "a1" }, { agents: READY_AGENTS }), false);
  assert.equal(canDispatchTask({ status: "completed", agent: "a1" }, { agents: READY_AGENTS }), false);
  assert.equal(canDispatchTask({ status: "review", agent: "a1" }, { agents: READY_AGENTS }), true);
});

test("dispatchBlockReason：各状态与阻塞原因按优先级返回", () => {
  const base = { agents: READY_AGENTS };
  assert.equal(dispatchBlockReason(null), "");
  assert.match(dispatchBlockReason({ status: "merged" }), /已合并/);
  assert.match(dispatchBlockReason({ status: "completed" }), /已完成/);
  assert.match(dispatchBlockReason({ status: "running" }), /执行中/);
  const expired = [{ id: "a1", exists: true, ok: true, expired: true }];
  assert.match(
    dispatchBlockReason({ status: "review", agent: "a1" }, { agents: expired }),
    /自检已过期/
  );
  assert.match(
    dispatchBlockReason({ status: "review", agent: "a2" }, base),
    /通过自检/
  );
  const contracts = [{ id: "c1", status: "locked", version: 3 }];
  assert.match(
    dispatchBlockReason({ status: "review", agent: "a1", contract_id: "c1", contract_version: 2 }, { ...base, contracts }),
    /契约已升版/
  );
  assert.match(
    dispatchBlockReason({ status: "review", agent: "a1" }, { ...base, busy: true }),
    /正在处理中/
  );
  assert.equal(dispatchBlockReason({ status: "review", agent: "a1" }, base), "");
});

test("dispatchSectorsText：询问不涉及板块", () => {
  assert.equal(dispatchSectorsText({ category: "询问" }), "不涉及板块");
});

test("dispatchSectorsText：agent 模式已批准 / 待提案 / 待评估", () => {
  const sectors = [{ id: "s1", name: "src" }];
  const approved = dispatchSectorsText({ sector_mode: "agent", sector_approved: true, sectors: ["s1"] }, sectors);
  assert.equal(approved, "src");
  const proposed = dispatchSectorsText(
    { sector_mode: "agent", sector_approved: false, proposal: { sectors: ["s1"] } },
    sectors
  );
  assert.match(proposed, /建议：src/);
  const pending = dispatchSectorsText({ sector_mode: "agent", sector_approved: false });
  assert.equal(pending, "由 Agent 评估决定");
});

test("dispatchSectorsText：fixed 模式列出板块，无板块回退整个项目", () => {
  const sectors = [{ id: "s1", name: "src" }];
  assert.equal(dispatchSectorsText({ sectors: ["s1"] }, sectors), "src");
  assert.equal(dispatchSectorsText({}), "整个项目");
});
