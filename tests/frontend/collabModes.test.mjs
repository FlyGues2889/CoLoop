import { test } from "vitest";
import assert from "node:assert/strict";
import {
  COLLAB_MODES,
  MODE_META,
  isCollabMode,
  modeLabel,
  normalizeFormMember,
  memberToRpc,
  isValidMember,
  normalizeMembers,
  membersValid,
  moveMember,
  addMember,
  removeMember,
  BATCH_STATUSES,
  batchStatusOf,
  batchStatusLabel,
  batchStatusTone,
  relayPlanOf,
  relayIndexOf,
  relayStepCount,
  relayCurrentStep,
  relayProgressText,
  isCompareCandidate,
  compareRoleLabel,
  modeOfTask,
} from "../../src/lib/collabModes.js";

test("COLLAB_MODES 覆盖四种执行方式，默认单个", () => {
  assert.deepEqual(COLLAB_MODES, ["single", "compare", "relay", "collab"]);
  assert.ok(isCollabMode("single"));
  assert.ok(!isCollabMode("weird"));
  assert.equal(modeLabel("compare"), "对比");
  assert.equal(modeLabel(""), MODE_META.single.label);
});

test("normalizeFormMember / memberToRpc：空值归一，字段对齐 RPC snake_case", () => {
  const m = normalizeFormMember({ agent: "codex", model: "gpt", thought_level: "high", thought_config_id: "c1" });
  assert.deepEqual(m, { agent: "codex", model: "gpt", thoughtLevel: "high", thoughtConfigId: "c1" });
  const rpc = memberToRpc(m);
  assert.deepEqual(rpc, { agent: "codex", model: "gpt", thought_level: "high", thought_config_id: "c1" });
  assert.equal(isValidMember({ agent: "  " }), false);
  assert.equal(isValidMember({ agent: "codex" }), true);
});

test("normalizeMembers：剔空、去重，少于 2 位报错", () => {
  const raw = [
    { agent: "codex", model: "a", thought_level: "high" },
    { agent: "codex", model: "a", thought_level: "high" },
    { agent: "" },
    { agent: "claude", model: "b", thought_level: "low" },
  ];
  const { members, errors } = normalizeMembers(raw);
  assert.equal(members.length, 2);
  assert.equal(errors.length, 0);
  assert.ok(membersValid(raw));

  const one = normalizeMembers([{ agent: "codex" }]);
  assert.equal(one.members.length, 1);
  assert.match(one.errors[0], /至少需要 2 位成员/);
  assert.equal(membersValid([{ agent: "codex" }]), false);
  assert.equal(normalizeMembers(null).members.length, 0);
});

test("moveMember：接力上移 / 下移，越界原样返回", () => {
  const list = [{ agent: "a" }, { agent: "b" }, { agent: "c" }];
  assert.deepEqual(moveMember(list, 0, "up"), list);
  assert.deepEqual(moveMember(list, 0, "down").map((m) => m.agent), ["b", "a", "c"]);
  assert.deepEqual(moveMember(list, 2, "down"), list);
  assert.deepEqual(moveMember(list, 2, "up").map((m) => m.agent), ["a", "c", "b"]);
});

test("addMember / removeMember：返回新数组，越界安全", () => {
  let list = addMember([], { agent: "a" });
  assert.equal(list.length, 1);
  list = addMember(list, { agent: "b" });
  assert.equal(list.length, 2);
  list = removeMember(list, 0);
  assert.equal(list.length, 1);
  assert.equal(removeMember(list, 9).length, 1);
});

test("批次状态：未知归为 running，文案与 tone 齐全", () => {
  for (const s of BATCH_STATUSES) {
    assert.ok(batchStatusLabel(s));
    assert.ok(batchStatusTone(s));
  }
  assert.equal(batchStatusOf({ status: "promoted" }), "promoted");
  assert.equal(batchStatusOf({ status: "weird" }), "running");
  assert.equal(batchStatusTone("weird"), "neutral");
});

test("接力进度：当前步骤与文案", () => {
  const task = {
    relay_plan: [
      { agent: "codex", model: "a" },
      { agent: "claude", model: "b" },
      { agent: "antigravity", model: "c" },
    ],
    relay_index: 1,
  };
  assert.equal(relayStepCount(task), 3);
  assert.deepEqual(relayCurrentStep(task), { index: 1, total: 3, agent: "claude" });
  assert.equal(relayProgressText(task), "接力 2/3 · claude");
  assert.equal(relayProgressText(task, (id) => ({ claude: "Claude" }[id])), "接力 2/3 · Claude");
  assert.equal(relayProgressText({}), "");
  // relay_index 越界回退到最后一位
  const clipped = relayCurrentStep({ relay_plan: [{ agent: "x" }], relay_index: 9 });
  assert.equal(clipped.index, 0);
  assert.equal(relayIndexOf({}), 0);
});

test("候选标识：角标与角色判断", () => {
  assert.equal(compareRoleLabel({ collab_role: "candidate", candidate_index: 3 }), "候选 #3");
  assert.equal(compareRoleLabel({ collab_role: "candidate" }), "候选");
  assert.equal(compareRoleLabel({ collab_role: "primary" }), "主任务");
  assert.equal(compareRoleLabel({}), "");
  assert.ok(isCompareCandidate({ collab_role: "candidate" }));
  assert.ok(!isCompareCandidate({ collab_role: "primary" }));
});

test("modeOfTask：接力 > 批次候选 > 契约 > 单个", () => {
  assert.equal(modeOfTask({ relay_plan: [{ agent: "a" }] }), "relay");
  assert.equal(modeOfTask({ collab_batch_id: "cb-1" }), "compare");
  assert.equal(modeOfTask({ contract_id: "c-1" }), "collab");
  assert.equal(modeOfTask({}), "single");
});
