import { ref } from "vue";

/* 契约编辑弹窗的两步步骤条：保存前必须填好名称与方案正文 / 条款，未满足时不能点进后续步骤 */
const editSteps = [
  { id: "contract", label: "方案与契约", icon: "description" },
  { id: "split", label: "拆分任务", icon: "view_kanban" },
];

export function useContractSteps(editing, clausesOf) {
  const editStep = ref(0);
  function contractStepValid(idx) {
    const e = editing.value;
    if (!e) return false;
    if (idx === 0) {
      return (
        !!String(e.title || "").trim() &&
        (!!String(e.body || "").trim() || clausesOf(e.clausesText).length > 0)
      );
    }
    return true;
  }
  function contractStepEnterable(idx) {
    if (!Number.isFinite(idx) || idx < 0) return false;
    if (idx <= editStep.value) return true;
    for (let i = editStep.value; i < idx; i++) {
      if (!contractStepValid(i)) return false;
    }
    return true;
  }
  function setEditStep(idx) {
    const max = editSteps.length - 1;
    const target = Math.max(0, Math.min(max, idx));
    if (target > editStep.value && !contractStepEnterable(target)) return;
    editStep.value = target;
  }
  function onEditStepChange(e) {
    const tag = e.target?.tagName;
    let idx = NaN;
    if (tag === "M3E-STEPPER") idx = Number(e.target.selectedIndex);
    else if (tag === "M3E-STEP") idx = Number(e.target.index);
    if (Number.isFinite(idx) && idx >= 0) setEditStep(idx);
  }
  return {
    editStep,
    editSteps,
    contractStepValid,
    contractStepEnterable,
    setEditStep,
    onEditStepChange,
  };
}