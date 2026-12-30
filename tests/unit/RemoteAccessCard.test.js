import { describe, test, expect, vi, beforeEach } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import RemoteAccessCard from "../../src/components/RemoteAccessCard.vue";

vi.mock("../../src/lib/tauri.js", () => ({
  invoke: vi.fn(),
}));
import { invoke } from "../../src/lib/tauri.js";

vi.mock("../../src/composables/useSnackbar.js", () => ({
  showSnackbar: vi.fn(),
  showError: vi.fn(),
}));

vi.mock("../../src/composables/useCli.js", () => ({
  copyWithToast: vi.fn(),
}));

function makeConfig(over = {}) {
  return {
    enabled: true,
    mode: "lan",
    ip: "",
    port: 45871,
    activeBind: "0.0.0.0:45871",
    activeMode: "lan",
    lanIps: [{ name: "WLAN", ip: "192.168.1.20" }],
    urls: ["http://192.168.1.20:45871"],
    ...over,
  };
}

function mountCard() {
  return mount(RemoteAccessCard, {
    global: {
      stubs: {
        Teleport: true,
      },
    },
  });
}

describe("RemoteAccessCard", () => {
  beforeEach(() => {
    invoke.mockReset();
  });

  test("加载中仅显示骨架屏，不渲染开关或操作按钮", () => {
    invoke.mockImplementation(() => new Promise(() => {}));
    const wrapper = mountCard();

    expect(wrapper.find(".remote-skeleton").exists()).toBe(true);
    expect(wrapper.find("m3e-switch").exists()).toBe(false);
    expect(wrapper.find(".empty").exists()).toBe(false);
    expect(wrapper.find("m3e-button").exists()).toBe(false);
  });

  test("开启态下关闭总开关会立即保存 enabled: false", async () => {
    invoke.mockImplementation((cmd, args) => {
      if (cmd === "service_remote_get") return Promise.resolve(makeConfig({ enabled: true }));
      if (cmd === "service_devices") return Promise.resolve([]);
      if (cmd === "service_remote_set") {
        return Promise.resolve(makeConfig({ enabled: args.enabled, activeMode: "loopback", activeBind: "", urls: [] }));
      }
      return Promise.resolve(null);
    });

    const wrapper = mountCard();
    await flushPromises();

    const sw = wrapper.find("m3e-switch");
    expect(sw.exists()).toBe(true);

    sw.element.checked = false;
    await sw.trigger("change");
    await flushPromises();

    expect(invoke).toHaveBeenCalledWith("service_remote_set", {
      enabled: false,
      mode: "lan",
      ip: "",
      port: 45871,
    });
  });

  test("lan 模式下端口输入框始终可见，复制按钮使用合法 variant='standard'，URL 与配对码保留原字体", async () => {
    invoke.mockImplementation((cmd) => {
      if (cmd === "service_remote_get") return Promise.resolve(makeConfig({ mode: "lan" }));
      if (cmd === "service_devices") return Promise.resolve([]);
      if (cmd === "service_pair_start") {
        return Promise.resolve({ code: "123456", expiresAt: Date.now() + 300000, urls: [] });
      }
      return Promise.resolve(null);
    });

    const wrapper = mountCard();
    await flushPromises();

    expect(wrapper.find('m3e-text-field[label="端口"]').exists()).toBe(true);
    const urlText = wrapper.find(".remote-url-text");
    expect(urlText.exists()).toBe(true);
    expect(urlText.classes()).not.toContain("mono");
    const copyBtn = wrapper.find('m3e-icon-button[aria-label="复制访问地址"]');
    expect(copyBtn.exists()).toBe(true);
    expect(copyBtn.attributes("variant")).toBe("standard");

    const pairBtn = wrapper.find('m3e-list[aria-label="配对码"] m3e-button');
    await pairBtn.trigger("click");
    await flushPromises();
    const pairCode = wrapper.find(".pair-code");
    expect(pairCode.exists()).toBe(true);
    expect(pairCode.classes()).not.toContain("mono");
  });

  test("加载失败时在关闭态下仍可见 cardError", async () => {
    invoke.mockImplementation((cmd) => {
      if (cmd === "service_remote_get") return Promise.reject(new Error("读取配置失败"));
      return Promise.resolve([]);
    });

    const wrapper = mountCard();
    await flushPromises();

    expect(wrapper.find(".remote-error").exists()).toBe(true);
    expect(wrapper.find(".remote-error").text()).toContain("读取配置失败");
  });

  test("已配对设备拆分为独立 m3e-list-item，刷新中仅显示设备骨架行", async () => {
    let resolveDevices;
    let firstDevices = true;
    invoke.mockImplementation((cmd) => {
      if (cmd === "service_remote_get") return Promise.resolve(makeConfig());
      if (cmd === "service_devices") {
        if (firstDevices) {
          firstDevices = false;
          return Promise.resolve([
            { id: "d1", name: "iPad", lastIp: "192.168.1.5", createdAt: 1700000000000, lastSeenAt: 1700000100000 },
            { id: "d2", name: "MacBook", lastIp: "192.168.1.8", createdAt: 1700000000000, lastSeenAt: 1700000200000 },
          ]);
        }
        return new Promise((r) => {
          resolveDevices = r;
        });
      }
      return Promise.resolve(null);
    });

    const wrapper = mountCard();
    await flushPromises();

    const devList = wrapper.find('m3e-list[aria-label="已配对设备"]');
    // 标题行 + 2 条设备行
    expect(devList.findAll("m3e-list-item").length).toBe(3);
    expect(devList.text()).toContain("iPad");
    expect(devList.text()).toContain("MacBook");

    // 点击刷新进入加载态：只保留标题行 + 骨架行，不再显示旧设备或空态
    const refreshBtn = devList.find("m3e-button");
    await refreshBtn.trigger("click");
    expect(devList.find(".device-skeleton").exists()).toBe(true);
    expect(devList.find(".device-name").exists()).toBe(false);
    expect(devList.find(".empty").exists()).toBe(false);

    resolveDevices([]);
    await flushPromises();
    expect(devList.find(".device-skeleton").exists()).toBe(false);
    expect(devList.find(".empty").exists()).toBe(true);
  });
});
