/* 集中引入用到的 @m3e/web 组件：每个模块自带自定义元素注册，只引入用得到的模块以控制体积 */
import "@m3e/web/theme";
import "@m3e/web/icon";
import "@m3e/web/button";
import "@m3e/web/button-group";
import "@m3e/web/icon-button";
import "@m3e/web/card";
import "@m3e/web/chips";
import "@m3e/web/nav-rail";
import "@m3e/web/menu";
import "@m3e/web/snackbar";
import "@m3e/web/dialog";
import "@m3e/web/text-field";
import "@m3e/web/number-field";
import "@m3e/web/textarea";
import "@m3e/web/select";
import "@m3e/web/dropdown";
import "@m3e/web/option";
import "@m3e/web/checkbox";
import "@m3e/web/switch";
import "@m3e/web/badge";
import "@m3e/web/divider";
import "@m3e/web/progress-indicator";
import "@m3e/web/loading-indicator";
import "@m3e/web/list";
import "@m3e/web/heading";
import "@m3e/web/form-field";
import "@m3e/web/tooltip";
import "@m3e/web/avatar";
import "@m3e/web/expansion-panel";
import "@m3e/web/callout";
import "@m3e/web/skeleton";
import "@m3e/web/tabs";
import "@m3e/web/fab";
import "@m3e/web/split-button";
import "@m3e/web/toolbar";
import "@m3e/web/app-bar";

/* m3e-icon 原生只认 outlined / rounded / sharp 三种 variant。
   补一个 rounded-fill 变体：基于 rounded，只是把 FILL 轴设为 1（filled）。
   <m3e-icon variant="rounded-fill"> 等价于 <m3e-icon variant="rounded" filled>。 */
const iconProto = customElements.get("m3e-icon")?.prototype;
const variantDesc = iconProto && Object.getOwnPropertyDescriptor(iconProto, "variant");
if (variantDesc?.get && variantDesc?.set) {
  Object.defineProperty(iconProto, "variant", {
    configurable: true,
    enumerable: variantDesc.enumerable,
    get() {
      return variantDesc.get.call(this);
    },
    set(value) {
      if (value === "rounded-fill") {
        variantDesc.set.call(this, "rounded");
        this.filled = true;
      } else {
        variantDesc.set.call(this, value);
      }
    },
  });
}

/* 单选控件必须始终有选中项。
   m3e 的 filter-chip / list-option 重复点击已选项会直接取消选中（set.value 变 null），
   与这里所有单选用法（状态筛选、分类、Agent、板块方式、会话列表、任务/活动切换）冲突，
   所以在 beforeinput 阶段拦掉「取消选中」这一步，保持 radio 语义。 */
document.addEventListener(
  "beforeinput",
  (e) => {
    const t = e.target;
    if (!t || typeof t.closest !== "function") return;
    if (t.tagName === "M3E-FILTER-CHIP") {
      const set = t.closest("m3e-filter-chip-set");
      if (set && !set.multi && t.selected) e.preventDefault();
    } else if (t.tagName === "M3E-LIST-OPTION") {
      const list = t.closest("m3e-selection-list");
      if (list && !list.multi && t.selected) e.preventDefault();
    } else if (t.tagName === "M3E-BUTTON" && t.toggle) {
      const group = t.closest("m3e-button-group");
      if (group && !group.multi && t.selected) e.preventDefault();
    }
  },
  true
);
