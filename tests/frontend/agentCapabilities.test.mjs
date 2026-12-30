import { test } from "vitest";
import assert from "node:assert/strict";
import { agentSupportsLoadSession } from "../../src/composables/useAgentCapabilities.js";

test("静态兜底表：antigravity 与 dsh 不支持恢复历史会话，其余受管平台支持", () => {
  assert.equal(agentSupportsLoadSession("antigravity"), false);
  assert.equal(agentSupportsLoadSession("dsh"), false);
  assert.equal(agentSupportsLoadSession("opencode"), true);
  assert.equal(agentSupportsLoadSession("workbuddy"), true);
  assert.equal(agentSupportsLoadSession("doubao"), true);
  assert.equal(agentSupportsLoadSession("unknown-agent"), false);
});

test("后端 agents 列表下发 supports_session_resume 时优先采用真实能力", () => {
  const agents = [
    { id: "custom-acp", supports_session_resume: true },
    { id: "no-load-acp", supports_session_resume: false },
    { id: "antigravity", supports_session_resume: false },
  ];
  assert.equal(agentSupportsLoadSession("custom-acp", agents), true);
  assert.equal(agentSupportsLoadSession("no-load-acp", agents), false);
  assert.equal(agentSupportsLoadSession("antigravity", agents), false);
  // 未命中列表时回退静态兜底表
  assert.equal(agentSupportsLoadSession("dsh", agents), false);
  assert.equal(agentSupportsLoadSession("opencode", agents), true);
});
