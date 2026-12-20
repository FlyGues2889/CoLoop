/* Agent 平台能力（与 ACP initialize 声明的能力对齐）：只用于前端按钮禁用状态，实际执行仍由后端校验 */
export const AGENT_CAPABILITIES = {
  opencode: { loadSession: true },
  workbuddy: { loadSession: true },
  dsh: { loadSession: false },
  doubao: { loadSession: true },
};

export function agentSupportsLoadSession(agentId) {
  return AGENT_CAPABILITIES[agentId]?.loadSession === true;
}
