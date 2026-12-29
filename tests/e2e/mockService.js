/* Playwright 浏览器内本地服务 Mock：
   在应用脚本执行前注入，替换全局 WebSocket 与令牌读取，使 src/lib/service.js 能完成握手、
   RPC 返回可控 mock、事件可推。纯前端冒烟不连真实后端 / 壳命令，mock 数据不含个人路径或真实用户信息。
   该函数会被 page.addInitScript 序列化进浏览器，函数体内不能引用外部变量。 */

export function mockInit() {
  // addInitScript 序列化函数体后拿不到模块作用域，数据必须定义在函数内部
  const MOCK_TASK = {
    id: 101,
    title: "演示任务",
    goal: "演示任务目标",
    status: "running",
    archived: false,
    agent: "demo-agent",
    branch: "demo/branch",
    worktree: "",
    changed_files: ["src/demo.js"],
    checkpoint_turns: 1,
    session_desynced: false,
    started_at: 1735000000000,
    updated_at: 1735000000000,
    created_at: 1735000000000,
    acceptance: [],
    permission_preset: null,
    parent_id: null,
    contract_id: null,
    replies: [],
    last_reply: null,
  };

  const MOCK_PROJECT = {
    root: "/mock/coloop-demo",
    name: "Demo",
    branch: "main",
    is_git: true,
    branches: [],
    sectors: [],
    couplings: [],
    snapshots: [],
    tasks: [],
    files: [],
    knowledge: [],
    agents: [],
  };
  const responses = {
    projects_list: [MOCK_PROJECT],
    project_open: MOCK_PROJECT,
    tasks_list: [MOCK_TASK],
    task_detail: { ...MOCK_TASK, replies: [], turns: [], reviews: [] },
    contract_list: [],
    list_agents: [],
    task_unattended_list: [],
    cli_status: [],
    agent_models: [],
    acp_catalog_list: [],
    integrations_shared: {},
    memory_get: {},
    combo_list: [],
    task_review_diff: { files: [], diff: "", base: "" },
    task_checkpoints: { turns: [] },
    task_journal: { entries: [] },
  };

  const ARRAY_METHODS = new Set([
    "tasks_list",
    "contract_list",
    "list_agents",
    "task_unattended_list",
    "cli_status",
    "agent_models",
    "acp_catalog_list",
    "audit_sessions",
    "audit_events",
    "knowledge_list",
    "combo_list",
  ]);

  function defaultResult(method) {
    return ARRAY_METHODS.has(method) ? [] : {};
  }

  const CONNECTING = 0;
  const OPEN = 1;
  const CLOSED = 3;

  class MockWebSocket {
    constructor(url) {
      this.url = url;
      this.readyState = CONNECTING;
      this.onopen = null;
      this.onmessage = null;
      this.onclose = null;
      this.onerror = null;
      setTimeout(() => {
        this.readyState = OPEN;
        if (this.onopen) this.onopen({});
      }, 0);
    }
    send(data) {
      let msg;
      try {
        msg = JSON.parse(data);
      } catch (_) {
        return;
      }
      if (msg && msg.op === "auth") {
        setTimeout(
          () =>
            this.onmessage &&
            this.onmessage({
              data: JSON.stringify({ op: "welcome", protocol: "v1", role: "owner" }),
            }),
          0,
        );
        return;
      }
      if (msg && typeof msg.id === "number") {
        const fallback = defaultResult(msg.method);
        const reply = Object.prototype.hasOwnProperty.call(responses, msg.method)
          ? responses[msg.method]
          : fallback;
        const result = typeof reply === "function" ? reply(msg.params) : reply;
        setTimeout(
          () =>
            this.onmessage &&
            this.onmessage({ data: JSON.stringify({ id: msg.id, ok: true, result }) }),
          0,
        );
      }
    }
    close() {
      this.readyState = CLOSED;
    }
    addEventListener() {}
    removeEventListener() {}
    dispatchEvent() {
      return true;
    }
  }
  MockWebSocket.CONNECTING = CONNECTING;
  MockWebSocket.OPEN = OPEN;
  MockWebSocket.CLOSED = CLOSED;

  window.WebSocket = MockWebSocket;
  try {
    localStorage.setItem("coloopDeviceToken", "mock-token");
    // 跳过首次启动配置向导，避免弹窗遮罩拦截导航点击
    localStorage.setItem("coloop.setupSeen", "1");
  } catch (_) {}
  window.__coloopMock = { responses, MOCK_TASK };
}

