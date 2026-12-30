import { describe, test, expect, vi, beforeEach } from "vitest";
import { ref } from "vue";
import { mount, flushPromises } from "@vue/test-utils";
import SettingsView from "../../src/components/SettingsView.vue";

const fetchListAgentsMock = vi.fn();
const fetchCliStatusMock = vi.fn();
const fetchPolicyInfoMock = vi.fn();
const fetchAppPathsMock = vi.fn();
const fetchAuditSessionsMock = vi.fn();
const cachedInvokeMock = vi.fn();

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
  CACHE_TTL: { tasks: 1000 },
  cacheKey: {
    policyInfo: (r) => `policy:${r}`,
    tasksList: (r) => `tasks:${r}`,
  },
  cachedInvoke: (...args) => cachedInvokeMock(...args),
  invalidateCached: vi.fn(),
  fetchListAgents: (...args) => fetchListAgentsMock(...args),
  fetchCliStatus: (...args) => fetchCliStatusMock(...args),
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
    fetchCliStatusMock.mockReset();
    fetchPolicyInfoMock.mockReset();
    fetchAppPathsMock.mockReset();
    fetchAuditSessionsMock.mockReset();
    cachedInvokeMock.mockReset();
  });

  test("初始加载中（含停在 about 分组）仅显示骨架屏，不渲染内容/FAB/关于页", () => {
    localStorage.setItem("coloop.settingsPage", "about");
    fetchListAgentsMock.mockImplementation(() => new Promise(() => {}));
    fetchCliStatusMock.mockImplementation(() => new Promise(() => {}));

    const wrapper = mountSettings();

    expect(wrapper.find(".sk-settings").exists()).toBe(true);
    expect(wrapper.find(".split").exists()).toBe(false);
    expect(wrapper.find("m3e-fab").exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="关于应用"]').exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="诊断与日志"]').exists()).toBe(false);
  });

  test("加载完成后可切换全部分组，点击刷新 FAB 回到纯骨架屏", async () => {
    fetchListAgentsMock.mockResolvedValue([
      { id: "opencode", display: "OpenCode", exists: true, model: "m1", bin: "opencode", args: [] },
    ]);
    fetchCliStatusMock.mockResolvedValue([
      { id: "opencode", exists: true, check_state: "ok", auth_state: "ok" },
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

    // 默认接入分组
    expect(wrapper.find(".sk-settings").exists()).toBe(false);
    expect(wrapper.find('m3e-list[aria-label="初始化步骤"]').exists()).toBe(true);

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

    // 点击刷新：回到纯骨架屏
    fetchListAgentsMock.mockImplementation(() => new Promise(() => {}));
    fetchCliStatusMock.mockImplementation(() => new Promise(() => {}));
    await wrapper.find("m3e-fab").trigger("click");
    expect(wrapper.find(".sk-settings").exists()).toBe(true);
    expect(wrapper.find(".split").exists()).toBe(false);
  });
});
