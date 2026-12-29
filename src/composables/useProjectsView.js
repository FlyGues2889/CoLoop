import { ago, fullTime } from "./useClock.js";
import { heatColor } from "../sectorInsights.js";
import { sectorLabel } from "../sectorLayout.js";
import { useProjectsCore } from "./projects/core.js";
import { useProjectsView as useProjectsViewModule } from "./projects/view.js";

/* 项目视图：薄壳，按职责聚合 projects/ 下各子模块并保持原有返回面 */
export function useProjectsView() {
  const S = {};
  Object.assign(S, useProjectsCore());
  Object.assign(S, useProjectsViewModule(S));

  /* 写回 setter（避免模板直接对解构 ref 赋值） */
  const setFocusSel = (v) => { S.focusSel.value = v; };
  const setSnapOpen = (v) => { S.snapOpen.value = v; };
  const setDetailId = (v) => { S.detailId.value = v; };
  const setDispatchTask = (v) => { S.dispatchTask.value = v; };

  return {
    ...S,
    /* 透传的工具函数 */
    ago,
    fullTime,
    heatColor,
    sectorLabel,
    /* 模板写回 setter */
    setFocusSel,
    setSnapOpen,
    setDetailId,
    setDispatchTask,
  };
}
