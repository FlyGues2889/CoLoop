import { describe, test, expect, vi, afterEach } from "vitest";
import { nextTick } from "vue";
import { mount } from "@vue/test-utils";
import AppDialog from "../../src/components/AppDialog.vue";

/* m3e-dialog 是原生自定义元素，happy-dom 下不升级，也没有 show()/hide()。
   在 HTMLElement 原型上挂桩方法，观测 AppDialog 对外层弹窗命令式 API 的调用。 */
const showSpy = vi.fn();
const hideSpy = vi.fn();

function mountDialog(props = { open: true }, slots = {}) {
  return mount(AppDialog, { attachTo: document.body, props, slots });
}

function enter() {
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
}

afterEach(() => {
  showSpy.mockClear();
  hideSpy.mockClear();
});

describe("AppDialog", () => {
  test("header / actions 插槽正常渲染", () => {
    const wrapper = mountDialog(
      { open: true },
      {
        header: `<div class="dlg-title">确认提交</div>`,
        actions: `<button class="btn-primary" variant="filled">确定</button><button class="btn-cancel" variant="text">取消</button>`,
      }
    );
    expect(wrapper.find(".dlg-title").text()).toBe("确认提交");
    expect(wrapper.find(".btn-primary").exists()).toBe(true);
    expect(wrapper.find(".btn-cancel").exists()).toBe(true);
    wrapper.unmount();
  });

  test("open=true 调 show()，open=false 调 hide()", async () => {
    HTMLElement.prototype.show = showSpy;
    HTMLElement.prototype.hide = hideSpy;
    try {
      const wrapper = mountDialog({ open: true });
      await nextTick();
      expect(showSpy).toHaveBeenCalledTimes(1);
      await wrapper.setProps({ open: false });
      expect(hideSpy).toHaveBeenCalledTimes(1);
      wrapper.unmount();
    } finally {
      delete HTMLElement.prototype.show;
      delete HTMLElement.prototype.hide;
    }
  });

  test("回车只触发最顶层弹窗的主按钮", async () => {
    const aPrimary = vi.fn();
    const bPrimary = vi.fn();

    const wrapperA = mountDialog(
      { open: true },
      { actions: `<button class="btn-a" variant="filled">A 确定</button>` }
    );
    wrapperA.find(".btn-a").element.addEventListener("click", aPrimary);

    const wrapperB = mountDialog(
      { open: true },
      { actions: `<button class="btn-b" variant="filled">B 确定</button>` }
    );
    wrapperB.find(".btn-b").element.addEventListener("click", bPrimary);

    // 栈顶为 B，回车只点 B
    enter();
    expect(bPrimary).toHaveBeenCalledTimes(1);
    expect(aPrimary).not.toHaveBeenCalled();

    // 关闭 B 后，栈顶回到 A，回车点 A
    wrapperB.unmount();
    await nextTick();
    enter();
    expect(aPrimary).toHaveBeenCalledTimes(1);

    wrapperA.unmount();
  });

  test("焦点在文本域时回车不触发主按钮", () => {
    const primary = vi.fn();
    const wrapper = mountDialog(
      { open: true },
      {
        actions: `<textarea class="dlg-input"></textarea><button class="btn-p" variant="filled">确定</button>`,
      }
    );
    wrapper.find(".btn-p").element.addEventListener("click", primary);
    wrapper.find(".dlg-input").element.focus();
    enter();
    expect(primary).not.toHaveBeenCalled();
    wrapper.unmount();
  });
});
