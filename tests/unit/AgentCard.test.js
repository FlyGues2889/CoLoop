import { describe, it, expect, vi } from "vitest";
import { mount } from "@vue/test-utils";
import { ref } from "vue";
import AgentCard from "../../src/components/agents/AgentCard.vue";
import { AGENTS_CTX } from "../../src/components/agents/agentsContext.js";
import { versionText } from "../../src/composables/useCli.js";

function makeCtx() {
  return {
    openId: ref(null),
    running: ref({}),
    rowBusy: ref({}),
    restartBusy: ref({}),
    restartReport: ref({}),
    customIds: ref(new Set()),
    acpCatalog: ref([]),
    toggle: vi.fn(),
    runOne: vi.fn(),
    refreshOne: vi.fn(),
    openConfig: vi.fn(),
    openAcpDialog: vi.fn(),
    restartProcesses: vi.fn(),
    askReset: vi.fn(),
    warnText: () => "",
    probeModel: vi.fn(),
    anyRunning: ref(false),
    copyWithToast: vi.fn(),
    primaryState: (s, busy) => {
      if (busy) return { tone: "accent", text: "自检中" };
      if (!s.exists) return { tone: "neutral", text: "未安装" };
      if (s.check_state === "ok") return { tone: "ok", text: "可控" };
      if (s.check_state === "expired") return { tone: "warn", text: "已过期" };
      return { tone: "neutral", text: "未自检" };
    },
    sourceText: (s) => (s.source === "detected" ? "自动发现" : "默认路径"),
    versionText,
    AUTH_LABEL: { ok: "已登录", missing: "未登录", unknown: "由 CLI 管理" },
    AUTH_TONE: { ok: "ok", missing: "warn", unknown: "neutral" },
    CHECK_LABEL: { ok: "可控", expired: "已过期", failed: "未通过", unchecked: "未自检" },
    CHECK_TONE: { ok: "ok", expired: "warn", failed: "bad", unchecked: "neutral" },
    fmt: (ts) => ts || "",
  };
}

function makeAgent(overrides = {}) {
  return {
    id: "workbuddy",
    display: "WorkBuddy Code",
    bin: "node.exe",
    args: ["codebuddy-acp-server"],
    source: "detected",
    exists: true,
    version: null,
    version_error: "node:internal/modules/cjs/loader:1433 Error: Cannot find module",
    check_state: "expired",
    auth_state: "unknown",
    model: "deepseek-v4.1-flash",
    model_note: null,
    managed: true,
    checkpoints: [],
    ...overrides,
  };
}

describe("AgentCard", () => {
  it("hides raw node stack traces from the version chip and updates reactively on prop changes", async () => {
    const wrapper = mount(AgentCard, {
      props: { agent: makeAgent() },
      global: {
        provide: { [AGENTS_CTX]: makeCtx() },
      },
    });

    expect(wrapper.find(".agent-chips").text()).toContain("版本未知");
    expect(wrapper.find(".agent-chips").text()).not.toContain("node:internal/modules/cjs/loader");
    expect(wrapper.text()).toContain("已过期");
    expect(wrapper.text()).toContain("deepseek-v4.1-flash");

    await wrapper.setProps({
      agent: makeAgent({
        bin: "custom-node.exe",
        version: "0.2.0-beta.16",
        version_error: null,
        check_state: "ok",
        model: "glm-5.3",
      }),
    });

    expect(wrapper.find(".agent-chips").text()).toContain("0.2.0-beta.16");
    expect(wrapper.text()).toContain("可控");
    expect(wrapper.find(".agent-chips").text()).toContain("glm-5.3");
    expect(wrapper.find(".agent-path").text()).toContain("custom-node.exe");
  });
});
