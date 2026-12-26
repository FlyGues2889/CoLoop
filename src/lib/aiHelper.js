/* AI 补全（契约方案 / 验收标准 / 门禁命令 / 联合验收）的指定 Agent 偏好，存本机；
   留空表示沿用各自默认规则（任务 Agent 或第一个就绪 Agent）。 */
const KEY = "coloop.aiHelperAgent";

export function getAiHelperAgent() {
  try {
    return String(localStorage.getItem(KEY) || "").trim();
  } catch (_) {
    return "";
  }
}

export function setAiHelperAgent(id) {
  const value = String(id || "").trim();
  try {
    if (value) localStorage.setItem(KEY, value);
    else localStorage.removeItem(KEY);
  } catch (_) {}
  return value;
}