import { describe, test, expect, vi, beforeEach } from "vitest";
import { ref } from "vue";
import { mount, flushPromises } from "@vue/test-utils";
import SettingsView from "../../src/components/SettingsView.vue";

const fetchListAgentsMock = vi.fn();
const fetchPolicyInfoMock = vi.fn();
const fetchAppPathsMock = vi.fn();
const fetchAuditSessionsMock = vi.fn();
const cachedInvokeMock = vi.fn();
const peekCachedMock = vi.fn();

vi.mock("../../src/lib/tauri.js", () => ({
  invoke: vi.fn(),
}));

vi.mock("../../src/composables/useSnackbar.js", () => ({
  showSnackbar: vi.fn(),
  showError: vi.fn(),
}));

vi.mock("../../src/composables/useCli.js", () => ({
  copyWithToast: vi.fn(),
}));

vi.mock("../../src/composables/useDiagnostics.js", () => ({
  exportDiagnostics: vi.fn(),
}));

vi.mock("../../src/composables/useProjectMemory.js", () => ({
  DEFAULT_ASK_TIMEOUT_SECS: 60,
  useProjectMemory: () => ({
    memory: ref(null),
    save: vi.fn(() => Promise.resolve(true)),
  }),
}));

vi.mock("../../src/composables/useSettingsUpdate.js", () => ({
  useSettingsUpdate: () => ({
    isDesktop: ref(false),
    currentVersion: ref("0.4.0"),
    updateStage: ref("idle"),
    updatePercent: ref(null),
    updateStatusText: ref(""),
    canInstallUpdate: ref(false),
    cancelUpdateDownload: vi.fn(),
    onUpdateButtonClick: vi.fn(),
    detachUpdateProgress: vi.fn(),
  }),
}));

vi.mock("../../src/composables/useInvokeCache.js", () => ({
  CACHE_TTL: { agents: 15000, policy: 15000, tasks: 8000, paths: 30000, auditSessions: 10000 },
  cacheKey: {
    listAgents: "list_agents",
    policyInfo: (r) => `policy:${r}`,
    tasksList: (r) => `tasks:${r}`,
    appPaths: (r) => `paths:${r}`,
    auditSessions: (n) => `sessions:${n}`,
  },
  peekCached: (...args) => peekCachedMock(...args),
  cachedInvoke: (...args) => cachedInvokeMock(...args),
  invalidateCached: vi.fn(),
  fetchListAgents: (...args) => fetchListAgentsMock(...args),
  fetchPolicyInfo: (...args) => fetchPolicyInfoMock(...args),
  fetchAppPaths: (...args) => fetchAppPathsMock(...args),
  fetchAuditSessions: (...args) => fetchAuditSessionsMock(...args),
}));

function mountSettings(project = { root: "", projects: [] }) {
  return mount(SettingsView, {
    global: {
      provide: {
        project,
        go: vi.fn(),
      },
      stubs: {
        Teleport: true,
        RemoteAccessCard: { template: '<div class="remote-stub">remote</div>' },
        SetupGuideDialog: { template: '<div class="guide-stub" />' },
      },
    },
  });
}

describe("SettingsView", () => {
  beforeEach(() => {
    localStorage.clear();
    fetchListAgentsMock.mockReset();
    fetchPolicyInfoMock.mockReset();
    fetchAppPathsMock.mockReset();
    fetchAuditSessionsMock.mockReset();
    cachedInvokeMock.mockReset();
    peekCachedMock.mockReset();
    peekCachedMock.mockReturnValue(undefined);
  });

  test("静态分组（about/appearance/behavior）在异步请求未返回时立即渲染且不阻塞导航", async () => {
    localStorage.setItem("coloop.settingsPage", "about");
    fetchListAgentsMock.mockImplementation(() => new Promise(() => {}));
    fetchAppPathsMock.mockImplementation(() => new Promise(() => {}));

    const wrapper = mountSettings();
    await flushPromises();

    expect(wrapper.find(".split").exists()).toBe(true);
    expect(wrapper.find(".panel-skeleton").exists()).toBe(false);
    expect(wrapper.find("m3e-fab").exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="关于应用"]').exists()).toBe(true);
    expect(wrapper.find('m3e-list[aria-label="诊断与日志"]').exists()).toBe(true);

    const nav = wrapper.find("m3e-selection-list.settings-nav-list");
    nav.element.value = "appearance";
    await nav.trigger("change");
    expect(wrapper.find('m3e-list[aria-label="外观与配色"]').exists()).toBe(true);

    nav.element.value = "behavior";
    await nav.trigger("change");
    expect(wrapper.find('m3e-list[aria-label="权限与项目记忆"]').exists()).toBe(true);
  });

  test("数据分组加载中仅显示骨架屏且隐藏 FAB，切到静态分组立即显示内容", async () => {
    fetchListAgentsMock.mockImplementation(() => new Promise(() => {}));
    fetchAppPathsMock.mockImplementation(() => new Promise(() => {}));

    const wrapper = mountSettings();
    await flushPromises();

    expect(wrapper.find(".split").exists()).toBe(true);
    expect(wrapper.find(".panel-skeleton").exists()).toBe(true);
    expect(wrapper.find("m3e-fab").exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="初始化步骤"]').exists()).toBe(false);

    const nav = wrapper.find("m3e-selection-list.settings-nav-list");
    nav.element.value = "about";
    await nav.trigger("change");
    expect(wrapper.find(".panel-skeleton").exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="关于应用"]').exists()).toBe(true);
  });

  test("加载完成后可切换全部分组，接入步骤复用 list_agents，点击刷新 FAB 回到纯骨架屏", async () => {
    fetchListAgentsMock.mockResolvedValue([
      { id: "opencode", display: "OpenCode", exists: true, ok: true, model: "m1", bin: "opencode", args: [] },
      { id: "doubao", display: "Doubao", exists: false, ok: null, model: null, bin: "doubao", args: [] },
    ]);
    fetchAppPathsMock.mockResolvedValue({
      audit_db: "/tmp/audit.db",
      checks_dir: "/tmp/checks",
      projects_file: "/tmp/projects.json",
      worktrees_dir: "",
      managed_dir: "/tmp/managed",
      probe_dir: "/tmp/probe",
      check_dir: "/tmp/check",
    });

    const wrapper = mountSettings();
    await flushPromises();

    // 默认接入分组（由 list_agents 推导 1/2 已找到、1 个可控）
    expect(wrapper.find(".panel-skeleton").exists()).toBe(false);
    const setupList = wrapper.find('m3e-list[aria-label="初始化步骤"]');
    expect(setupList.exists()).toBe(true);
    expect(setupList.text()).toContain("1/2 已找到");
    expect(setupList.text()).toContain("1 个可控");

    const nav = wrapper.find("m3e-selection-list.settings-nav-list");
    const switchTo = async (pageId) => {
      nav.element.value = pageId;
      await nav.trigger("change");
    };

    await switchTo("behavior");
    expect(wrapper.find('m3e-list[aria-label="权限与项目记忆"]').exists()).toBe(true);

    await switchTo("remote");
    expect(wrapper.find(".remote-stub").exists()).toBe(true);

    await switchTo("appearance");
    const appList = wrapper.find('m3e-list[aria-label="外观与配色"]');
    expect(appList.exists()).toBe(true);
    expect(appList.findAll("m3e-list-item").length).toBe(1);
    expect(appList.find('m3e-button-group[slot="trailing"]').exists()).toBe(true);

    await switchTo("agents");
    expect(wrapper.find('m3e-list[aria-label="AI 补全"]').exists()).toBe(true);
    expect(wrapper.find('m3e-list[aria-label="CLI 检测"]').exists()).toBe(true);

    await switchTo("storage");
    expect(wrapper.find('m3e-list[aria-label="本地存储路径"]').exists()).toBe(true);
    expect(wrapper.find('m3e-icon-button[aria-label="复制审计库路径"]').attributes("variant")).toBe("standard");

    await switchTo("about");
    expect(wrapper.find('m3e-list[aria-label="关于应用"]').exists()).toBe(true);
    expect(wrapper.find('m3e-list[aria-label="诊断与日志"]').exists()).toBe(true);

    // 切回 storage 点击刷新：当前面板回到纯骨架屏且隐藏 FAB
    await switchTo("storage");
    fetchListAgentsMock.mockImplementation(() => new Promise(() => {}));
    fetchAppPathsMock.mockImplementation(() => new Promise(() => {}));
    await wrapper.find("m3e-fab").trigger("click");
    expect(wrapper.find(".panel-skeleton").exists()).toBe(true);
    expect(wrapper.find("m3e-fab").exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="本地存储路径"]').exists()).toBe(false);
  });

  test("命中缓存时立即渲染 setup / agents / storage 且不发起重复请求", async () => {
    const cachedAgents = [
      { id: "opencode", display: "OpenCode", exists: true, ok: true, model: "m1", bin: "opencode", args: [] },
    ];
    const cachedPaths = {
      audit_db: "/tmp/audit.db",
      checks_dir: "/tmp/checks",
      projects_file: "/tmp/projects.json",
      worktrees_dir: "",
      managed_dir: "/tmp/managed",
      probe_dir: "/tmp/probe",
      check_dir: "/tmp/check",
    };
    peekCachedMock.mockImplementation((key) => {
      if (key === "list_agents") return cachedAgents;
      if (key === "paths:") return cachedPaths;
      return undefined;
    });

    const wrapper = mountSettings();
    await flushPromises();

    expect(wrapper.find(".panel-skeleton").exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="初始化步骤"]').exists()).toBe(true);
    expect(fetchListAgentsMock).not.toHaveBeenCalled();
    expect(fetchAppPathsMock).not.toHaveBeenCalled();
  });
});
