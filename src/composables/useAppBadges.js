import { computed } from "vue";
import { entryOf } from "./useProjectScan.js";
import { isUnsettled } from "../lib/settlement.js";

/* 导航角标派生：任务未完成 / 待收尾 / 执行中计数，以及待处理分支计数与角标文案 */
export function useAppBadges(getRoot, showContractTasks) {
  const navTasks = computed(() => {
    const tasks = entryOf(getRoot())?.tasks || [];
    return showContractTasks.value ? tasks : tasks.filter((t) => !t.contract_id);
  });
  const unfinishedTasks = computed(() =>
    navTasks.value.filter((t) => !t.archived && !["merged", "completed"].includes(t.status))
  );
  /* 未收尾任务角标：partial / interrupted / uncertain 状态，需人工重试或确认；已归档不再提醒 */
  const unsettledTasks = computed(() =>
    navTasks.value.filter((t) => !t.archived && isUnsettled(t))
  );
  const runningCount = computed(() => {
    return navTasks.value.filter((t) => !t.archived && t.status === "running").length;
  });
  /* 分支角标只数「待处理分支」：有任务对应的按任务状态判断（已合并 / 已完成不算，
     待审查、已终止等都算）；没有任务对应的孤立分支，只有 ahead > 0 或 changed > 0 才计数 */
  const pendingBranches = computed(() => {
    const entry = entryOf(getRoot());
    const info = entry?.info;
    if (!info?.is_git) return [];
    const tasks = entry?.tasks || [];
    return (info.branches || []).filter((b) => {
      if (!b.name || b.name === info.main_branch) return false;
      const t = tasks.find((x) => x.branch === b.name);
      if (t) return !["merged", "completed"].includes(t.status);
      return (b.ahead || 0) > 0 || (b.changed || 0) > 0;
    });
  });

  function badgeOf(id) {
    if (id === "tasks") return unfinishedTasks.value.length;
    if (id === "branches") return pendingBranches.value.length;
    /* 协作组不显示角标 */
    return 0;
  }
  function badgeDetailOf(id) {
    if (id === "tasks") {
      return runningCount.value
        ? ` 个未完成 / 未合并的任务，其中 ${runningCount.value} 个正在执行`
        : " 个未完成 / 未合并的任务";
    }
    if (id === "branches") return " 个待处理分支";
    return "";
  }
  function badgeTitleOf(id) {
    return badgeOf(id) ? `${badgeOf(id)}${badgeDetailOf(id)}` : "";
  }

  return {
    navTasks, unfinishedTasks, unsettledTasks, runningCount, pendingBranches,
    badgeOf, badgeDetailOf, badgeTitleOf,
  };
}
