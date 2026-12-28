import { test } from "node:test";
import assert from "node:assert/strict";
import {
  COMBO_NAME_MIN,
  COMBO_NAME_MAX,
  normalizeMember,
  comboMemberKey,
  comboMembersKey,
  normalizeCombo,
  memberMatches,
  memberAvailability,
  dedupeComboError,
  comboAvailableMembers,
} from "../../src/lib/combos.js";

const AGENTS = [
  { id: "a1", display: "Alpha", exists: true, ok: true },
  { id: "a2", display: "Beta", exists: true, ok: false, expired: true },
  { id: "a3", display: "Gamma", exists: false },
];

test("normalizeMember：去空白，空模型 / 思考强度归 null，兼容 thoughtLevel 字段", () => {
  assert.deepEqual(normalizeMember({ agent: " a1 ", model: " M-X ", thought_level: " deep " }), {
    agent: "a1",
    model: "M-X",
    thought_level: "deep",
  });
  assert.deepEqual(normalizeMember({ agent: "a1", thoughtLevel: "fast" }), {
    agent: "a1",
    model: null,
    thought_level: "fast",
  });
  assert.deepEqual(normalizeMember({}), { agent: "", model: null, thought_level: null });
});

test("comboMemberKey：agent|model|thought_level 拼接", () => {
  assert.equal(comboMemberKey({ agent: "a1", model: "M-X", thought_level: "deep" }), "a1|M-X|deep");
  assert.equal(comboMemberKey({ agent: "a1" }), "a1||");
});

test("comboMembersKey：成员集合顺序无关，排序后拼接", () => {
  const m1 = [{ agent: "a1" }, { agent: "a2" }];
  const m2 = [{ agent: "a2" }, { agent: "a1" }];
  assert.equal(comboMembersKey(m1), comboMembersKey(m2));
});

test("normalizeCombo：名称长度校验、成员缺失 Agent 报错，字段归一", () => {
  const ok = normalizeCombo({ id: " c1 ", name: " 双剑合璧 ", members: [{ agent: "a1", model: "M-X" }] });
  assert.equal(ok.id, "c1");
  assert.equal(ok.name, "双剑合璧");
  assert.deepEqual(ok.errors, []);
  assert.equal(ok.members[0].agent, "a1");

  const bad = normalizeCombo({ name: "x", members: [{ agent: "" }, { agent: "a2" }] });
  assert.equal(bad.errors.length, 2);
  assert.match(bad.errors[0], /组合名称需/);
  assert.match(bad.errors[1], /缺少 Agent/);

  const longName = normalizeCombo({ name: "x".repeat(COMBO_NAME_MAX + 1), members: [] });
  assert.match(longName.errors[0], /组合名称需/);
  assert.equal(longName.errors.includes("组合至少包含一个成员"), true);
  assert.ok(COMBO_NAME_MIN >= 2);
});

test("memberMatches：三字段一致才算匹配", () => {
  assert.equal(memberMatches({ agent: "a1", model: "M-X" }, { agent: "a1", model: "M-X" }), true);
  assert.equal(memberMatches({ agent: "a1", model: "M-X" }, { agent: "a1", model: "M-Y" }), false);
  assert.equal(memberMatches({ agent: "a1" }, { agent: "a1", thought_level: "deep" }), false);
});

test("memberAvailability：未知 Agent / 未安装 / 未通过自检 / 过期", () => {
  const unknown = memberAvailability({ agent: "zz" }, AGENTS);
  assert.equal(unknown.available, false);
  assert.match(unknown.reason, /未知 Agent zz/);

  const missing = memberAvailability({ agent: "a3" }, AGENTS);
  assert.equal(missing.available, false);
  assert.match(missing.reason, /CLI 未安装/);

  const expired = memberAvailability({ agent: "a2" }, AGENTS);
  assert.equal(expired.available, false);
  assert.match(expired.reason, /自检已过期/);

  const fresh = memberAvailability({ agent: "a1" }, AGENTS, () => [{ value: "M-X" }], () => [{ value: "deep" }]);
  assert.equal(fresh.available, true);
  assert.equal(fresh.reason, "");
});

test("memberAvailability：模型 / 思考强度不在可用列表时不可用", () => {
  const modelBad = memberAvailability({ agent: "a1", model: "M-Z" }, AGENTS, () => [{ value: "M-X" }]);
  assert.equal(modelBad.available, false);
  assert.match(modelBad.reason, /模型 M-Z/);

  const thoughtBad = memberAvailability(
    { agent: "a1", thought_level: "slow" },
    AGENTS,
    () => [],
    () => [{ value: "deep" }]
  );
  assert.equal(thoughtBad.available, false);
  assert.match(thoughtBad.reason, /思考强度 slow/);
});

test("dedupeComboError：成员集合一致即重复（顺序无关），编辑排除自身", () => {
  const existing = [
    { id: "c1", name: "旧组合", members: [{ agent: "a1" }, { agent: "a2" }] },
    { id: "c2", name: "另一个", members: [{ agent: "a3" }] },
  ];
  assert.match(
    dedupeComboError(existing, { members: [{ agent: "a2" }, { agent: "a1" }] }),
    /旧组合/
  );
  assert.match(
    dedupeComboError(existing, { members: [{ agent: "a3" }] }),
    /另一个/
  );
  assert.equal(dedupeComboError(existing, { members: [{ agent: "a1" }, { agent: "a2" }] }, "c1"), "");
});

test("comboAvailableMembers：本地不可用或后端标记不可用均判不可用，原因兜底", () => {
  const members = comboAvailableMembers(
    { members: [{ agent: "a1", model: "M-X" }, { agent: "a2" }, { agent: "a1", available: false, reason: "后端原因" }] },
    AGENTS,
    () => [{ value: "M-X" }]
  );
  assert.equal(members[0].available, true);
  assert.equal(members[1].available, false);
  assert.match(members[1].reason, /自检已过期/);
  assert.equal(members[2].available, false);
  assert.equal(members[2].reason, "后端原因");
});
