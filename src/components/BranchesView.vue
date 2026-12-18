<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import ModalDialog from "./ModalDialog.vue";

const proj = inject("project");
const go = inject("go", () => {});

const info = ref(null);
const tasks = ref([]);
const pre = ref({});
const logs = ref({});
const merging = ref(null);
const deleting = ref(null);
const completing = ref(null);
const confirmDel = ref(null);
const flash = ref("");
const error = ref("");
const loading = ref(false);
const selectedKey = ref("");
const filter = ref("all");

const STATUS = {
  draft: { label: "草稿", cls: "neutral" },
  awaiting_approval: { label: "待审批", cls: "warn" },
  running: { label: "执行中", cls: "accent" },
  review: { label: "待审查", cls: "warn" },
  merged: { label: "已合并", cls: "ok" },
  completed: { label: "已完成", cls: "ok" },
  terminated: { label: "已终止", cls: "neutral" },
  failed: { label: "失败", cls: "bad" },
};
const DONE_STATUSES = ["merged", "completed"];

function statusOf(s) {
  return STATUS[s] || { label: s || "未知", cls: "neutral" };
}

const FILTERS = [
  { id: "all", label: "全部" },
  { id: "task", label: "任务分支" },
  { id: "other", label: "其他分支" },
  { id: "history", label: "历史记录" },
];

const taskBranches = computed(() => (info.value?.branches || []).filter((b) => b.name.startsWith("task/")));
const otherBranches = computed(() => (info.value?.branches || []).filter((b) => !b.name.startsWith("task/")));
const worktreeCount = computed(() => (info.value?.branches || []).filter((b) => b.worktree).length);
const historyTasks = computed(() =>
  tasks.value
    .filter((t) => t.branch && ["merged", "completed", "terminated", "failed"].includes(t.status))
    .slice()
    .sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0))
);

function taskFor(branch) {
  return tasks.value.find((t) => t.branch === branch) || null;
}

function ago(ts) {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  if (isNaN(d)) return "";
  const diff = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000));
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  return d.toLocaleDateString("zh-CN");
}

const sections = computed(() => {
  if (!info.value) return [];
  return [
    {
      id: "task",
      label: "任务分支",
      items: taskBranches.value.map((b) => {
        const t = taskFor(b.name);
        return {
          key: `b:${b.name}`,
          kind: "branch",
          branch: b,
          task: t,
          pill: { cls: "accent", text: "任务分支" },
          sub: t ? t.title : "未关联任务",
          time: b.time,
        };
      }),
    },
    {
      id: "other",
      label: "其他分支",
      items: otherBranches.value.map((b) => ({
        key: `b:${b.name}`,
        kind: "branch",
        branch: b,
        task: taskFor(b.name),
        pill:
          b.name === info.value.branch
            ? { cls: "ok", text: "当前" }
            : { cls: "neutral", text: "分支" },
        sub: b.subject || "无提交",
        time: b.time,
      })),
    },
    {
      id: "history",
      label: "历史记录",
      items: historyTasks.value.map((t) => ({
        key: `h:${t.id}`,
        kind: "history",
        task: t,
        branchName: t.branch,
        pill: { cls: statusOf(t.status).cls, text: statusOf(t.status).label },
        sub: t.title,
        time: t.updated_at,
      })),
    },
  ];
});

const visibleSections = computed(() =>
  sections.value.filter((sec) => filter.value === "all" || filter.value === sec.id)
);

const sel = computed(() => {
  if (!selectedKey.value) return null;
  const idx = selectedKey.value.indexOf(":");
  const kind = selectedKey.value.slice(0, idx);
  const key = selectedKey.value.slice(idx + 1);
  if (kind === "b") {
    const b = (info.value?.branches || []).find((x) => x.name === key);
    return b ? { kind: "branch", key: selectedKey.value, branch: b, task: taskFor(key) } : null;
  }
  const t = tasks.value.find((x) => x.id === key);
  return t ? { kind: "history", key: selectedKey.value, task: t } : null;
});

const selLog = computed(() => {
  const name = sel.value?.kind === "branch" ? sel.value.branch.name : sel.value?.task?.branch || "";
  return name ? logs.value[name] || null : null;
});

const selBranchName = computed(() =>
  sel.value?.kind === "branch" ? sel.value.branch.name : sel.value?.task?.branch || ""
);

function selectItem(key) {
  selectedKey.value = key;
}

function ensureSelection() {
  const keys = [];
  for (const sec of sections.value) for (const it of sec.items) keys.push(it.key);
  if (!keys.includes(selectedKey.value)) selectedKey.value = keys[0] || "";
}

function gatePre(branch) {
  const p = pre.value[branch];
  if (!p || p.loading) return { cls: "wait", text: "预检中" };
  if (p.error) return { cls: "bad", text: p.error };
  if (p.clean) return { cls: "ok", text: "无冲突" };
  return { cls: "bad", text: `冲突：${(p.conflicts || []).join("、") || p.message}` };
}

function gateAcceptance(branch) {
  const t = taskFor(branch);
  if (!t) return { cls: "neutral", text: "未关联任务" };
  if (!t.acceptance.length) return { cls: "ok", text: "无验收标准" };
  const done = t.acceptance.filter((a) => a.done).length;
  if (done === t.acceptance.length) return { cls: "ok", text: `${done}/${t.acceptance.length} 全部勾选` };
  return { cls: "wait", text: `${done}/${t.acceptance.length} 未完成` };
}

function gateTest() {
  return { cls: "neutral", text: "未配置" };
}

/* 合并/删除的前置条件；返回空串表示可执行 */
function blockReason(branch) {
  const b = (info.value?.branches || []).find((x) => x.name === branch);
  if (!b) return "分支不存在";
  if (b.name === info.value.branch) return "当前所在分支";
  const t = taskFor(branch);
  if (t && t.status === "running") return "任务执行中，等执行结束";
  return "";
}

function mergeBlockReason(branch) {
  const b = (info.value?.branches || []).find((x) => x.name === branch);
  const base = blockReason(branch);
  if (base) return base;
  if (!b.ahead) return "没有领先主分支的提交，无需合并";
  return "";
}

async function precheckOne(branch, root) {
  pre.value = { ...pre.value, [branch]: { loading: true } };
  try {
    const res = await invoke("branch_check", { root, branch });
    pre.value = {
      ...pre.value,
      [branch]: { loading: false, clean: res.clean, conflicts: res.conflicts, message: res.message },
    };
  } catch (e) {
    pre.value = { ...pre.value, [branch]: { loading: false, error: String(e) } };
  }
}

async function loadLog(branch) {
  if (!branch || !proj.root) return;
  if (logs.value[branch] && !logs.value[branch].error) return;
  logs.value = { ...logs.value, [branch]: { loading: true, commits: [] } };
  try {
    const commits = await invoke("branch_log", { root: proj.root, branch, limit: 50 });
    logs.value = { ...logs.value, [branch]: { loading: false, commits } };
  } catch (e) {
    logs.value = { ...logs.value, [branch]: { loading: false, commits: [], error: String(e) } };
  }
}

async function refresh(showFlash = false) {
  error.value = "";
  if (!proj.root) {
    info.value = null;
    return;
  }
  loading.value = true;
  if (showFlash) flash.value = "";
  try {
    info.value = await invoke("project_open", { root: proj.root });
    tasks.value = await invoke("tasks_list", { root: proj.root });
    pre.value = {};
    logs.value = {};
    if (info.value.is_git) {
      for (const b of taskBranches.value) await precheckOne(b.name, proj.root);
    }
    ensureSelection();
    if (selBranchName.value) loadLog(selBranchName.value);
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

/* 合并：冲突预检是必要前置流程，预检通过才真正合并；冲突则中止 */
async function mergeBranch(branch) {
  if (merging.value || deleting.value) return;
  const reason = mergeBlockReason(branch);
  if (reason) {
    error.value = reason;
    return;
  }
  error.value = "";
  flash.value = "";
  merging.value = branch;
  try {
    await precheckOne(branch, proj.root);
    const p = pre.value[branch];
    if (!p || p.loading || !p.clean) {
      const conflicts = (p?.conflicts || []).join("、");
      error.value = `冲突预检未通过，已中止合并：${conflicts || p?.error || p?.message || "未知原因"}`;
      return;
    }
    const res = await invoke("branch_merge_run", { root: proj.root, branch });
    flash.value = res.message;
    selectedKey.value = "";
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    merging.value = null;
  }
}

/* 手动标记完成：系统未识别到完成时兜底 */
async function markCompleteBranch(branch) {
  if (!branch || completing.value) return;
  error.value = "";
  flash.value = "";
  completing.value = branch;
  try {
    const res = await invoke("branch_mark_complete", { root: proj.root, branch });
    flash.value = res.message || `已标记完成：${branch}`;
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    completing.value = null;
  }
}

async function markCompleteTask(t) {
  if (!t || completing.value) return;
  error.value = "";
  flash.value = "";
  completing.value = t.branch || t.id;
  try {
    await invoke("task_mark_complete", { root: proj.root, id: t.id });
    flash.value = `「${t.title}」已标记完成`;
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    completing.value = null;
  }
}

function askDelete(branch) {
  confirmDel.value = { branch };
}

async function removeBranch(force) {
  const branch = confirmDel.value?.branch;
  if (!branch || deleting.value) return;
  confirmDel.value = null;
  error.value = "";
  flash.value = "";
  deleting.value = branch;
  try {
    const res = await invoke("branch_delete_run", { root: proj.root, branch, force });
    flash.value = res.message;
    selectedKey.value = "";
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    deleting.value = null;
  }
}

watch(
  () => selBranchName.value,
  (b) => {
    if (b) loadLog(b);
  }
);

watch(filter, () => {
  const first = visibleSections.value.find((s) => s.items.length)?.items[0];
  if (first) selectedKey.value = first.key;
  else if (filter.value !== "all" && !visibleSections.value.some((s) => s.items.length)) {
    selectedKey.value = "";
  }
});

watch(
  () => proj.root,
  () => {
    flash.value = "";
    selectedKey.value = "";
    info.value = null;
    tasks.value = [];
    refresh();
  },
  { immediate: true }
);
</script>

<template>
  <div class="page br-page" :class="{ 'fixed-layout': !!(info && info.is_git) }">
    <header class="page-head">
      <h1>分支</h1>
      <div v-if="proj.root" class="page-actions">
        <button class="btn btn-tonal" :disabled="loading" @click="refresh(true)">
          <span class="msr" :class="{ 'spin-icon': loading }" aria-hidden="true">refresh</span>
          {{ loading ? "刷新中" : "刷新" }}
        </button>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>
    <p v-if="flash" class="flash">{{ flash }}</p>

    <div v-if="!proj.root" class="empty-card">
      <p class="empty-title">还没有项目</p>
      <div class="empty-actions">
        <button class="btn btn-primary" @click="go('map')">
          <span class="msr" aria-hidden="true">map</span>去地图
        </button>
      </div>
    </div>

    <template v-else-if="info">
      <div v-if="!info.is_git" class="empty-card">
        <p class="empty-title">{{ info.name }} 还不是 Git 仓库</p>
        <p class="empty-sub">在项目目录执行 <code>git init</code> 并首次提交</p>
      </div>

      <template v-else>
        <div class="stats">
          <div class="stat"><span class="num">{{ info.branches.length }}</span><span class="lab">分支</span></div>
          <div class="stat"><span class="num">{{ taskBranches.length }}</span><span class="lab">任务分支</span></div>
          <div class="stat"><span class="num">{{ worktreeCount }}</span><span class="lab">Worktree</span></div>
          <div class="stat"><span class="num">{{ historyTasks.length }}</span><span class="lab">历史记录</span></div>
        </div>

        <div class="chips filter-row">
          <button
            v-for="f in FILTERS"
            :key="f.id"
            class="chip-btn"
            :class="{ on: filter === f.id }"
            @click="filter = f.id"
          >
            {{ f.label }}
            <span class="cnt">{{ f.id === "all" ? sections.reduce((n, s) => n + s.items.length, 0) : sections.find((s) => s.id === f.id)?.items.length || 0 }}</span>
          </button>
        </div>

        <div class="br-split">
          <!-- 左侧：按分支分类的列表 -->
          <div class="br-list">
            <template v-if="visibleSections.some((s) => s.items.length)">
              <div v-for="sec in visibleSections" :key="sec.id" class="br-section">
                <div class="br-sec-head">
                  <span>{{ sec.label }}</span>
                  <span class="br-sec-count">{{ sec.items.length }}</span>
                </div>
                <div class="list">
                  <button
                    v-for="it in sec.items"
                    :key="it.key"
                    class="item-btn"
                    :class="{ on: selectedKey === it.key }"
                    @click="selectItem(it.key)"
                  >
                    <div class="row">
                      <span class="ttl mono">{{ it.kind === "branch" ? it.branch.name : it.branchName }}</span>
                      <span class="grow"></span>
                      <span class="pill" :class="it.pill.cls">{{ it.pill.text }}</span>
                    </div>
                    <div class="tmeta">
                      <span v-if="it.kind === 'branch' && it.task">{{ it.task.title }}</span>
                      <span v-else-if="it.kind === 'branch'">{{ it.branch.subject || "无提交" }}</span>
                      <span v-else>{{ it.task.title }}</span>
                      <span class="grow"></span>
                      <span>{{ ago(it.time) }}</span>
                    </div>
                  </button>
                </div>
              </div>
            </template>
            <div v-else class="empty-card">
              <p class="empty-title">{{ filter === "history" ? "还没有历史记录" : "没有该类分支" }}</p>
            </div>
          </div>

          <!-- 右侧：详情 + 提交历史 -->
          <div class="detail-col">
            <section v-if="sel && sel.kind === 'branch'" class="panel detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3 class="mono">{{ sel.branch.name }}</h3>
                  </div>
                  <span class="pill" :class="sel.branch.name === info.branch ? 'ok' : 'accent'">
                    {{ sel.branch.name === info.branch ? "当前" : "分支" }}
                  </span>
                </div>

                <div class="row ops">
                  <button
                    class="btn btn-primary"
                    :disabled="!!mergeBlockReason(sel.branch.name) || !!merging || !!deleting"
                    @click="mergeBranch(sel.branch.name)"
                  >
                    <span
                      class="msr"
                      :class="{ 'spin-icon': merging === sel.branch.name }"
                      aria-hidden="true"
                    >{{ merging === sel.branch.name ? "progress_activity" : "merge" }}</span>
                    {{ merging === sel.branch.name ? "预检并合并中" : "合并到主分支" }}
                  </button>
                  <button
                    v-if="sel.task && !DONE_STATUSES.includes(sel.task.status)"
                    class="btn btn-tonal"
                    :disabled="!!merging || !!deleting || completing === sel.branch.name"
                    title="系统未识别完成时，手动把分支关联的任务标记为已完成"
                    @click="markCompleteBranch(sel.branch.name)"
                  >
                    <span
                      class="msr"
                      :class="{ 'spin-icon': completing === sel.branch.name }"
                      aria-hidden="true"
                    >{{ completing === sel.branch.name ? "progress_activity" : "task_alt" }}</span>
                    {{ completing === sel.branch.name ? "标记中" : "标记完成" }}
                  </button>
                  <button
                    class="btn btn-tonal"
                    :disabled="sel.branch.name === info.branch || !!merging || !!deleting"
                    @click="askDelete(sel.branch.name)"
                  >
                    <span class="msr" aria-hidden="true">delete</span>
                    {{ deleting === sel.branch.name ? "删除中" : "删除分支" }}
                  </button>
                  <span class="grow"></span>
                  <button v-if="sel.task" class="btn btn-ghost btn-sm" @click="go('tasks')">
                    <span class="msr" aria-hidden="true">checklist</span>去任务
                  </button>
                </div>
                <p v-if="mergeBlockReason(sel.branch.name)" class="tiny op-hint">
                  {{ mergeBlockReason(sel.branch.name) }}
                </p>
              </div>

              <div class="detail-scroll scroll-y">
                <div class="meta-grid">
                  <div v-if="sel.branch.ahead"><span class="mk">领先主分支</span><span class="mv">{{ sel.branch.ahead }} 提交</span></div>
                  <div v-if="sel.branch.changed"><span class="mk">改动文件</span><span class="mv">{{ sel.branch.changed }}</span></div>
                  <div><span class="mk">最近提交</span><span class="mv">{{ sel.branch.subject || "无提交" }}</span></div>
                  <div><span class="mk">时间</span><span class="mv">{{ ago(sel.branch.time) }}</span></div>
                  <div v-if="sel.branch.worktree"><span class="mk">Worktree</span><span class="mv mono">{{ sel.branch.worktree }}</span></div>
                </div>

                <template v-if="sel.task">
                  <div class="task-line">
                    <span class="pill" :class="statusOf(sel.task.status).cls">{{ statusOf(sel.task.status).label }}</span>
                    <b>{{ sel.task.title }}</b>
                  </div>
                  <div class="gates">
                    <div class="gate"><span class="gk">冲突预检</span><span class="pill" :class="gatePre(sel.branch.name).cls">{{ gatePre(sel.branch.name).text }}</span></div>
                    <div class="gate"><span class="gk">验收标准</span><span class="pill" :class="gateAcceptance(sel.branch.name).cls">{{ gateAcceptance(sel.branch.name).text }}</span></div>
                    <div class="gate"><span class="gk">测试通过</span><span class="pill" :class="gateTest().cls">{{ gateTest().text }}</span></div>
                  </div>
                </template>

                <div class="group-label"><span>提交历史</span></div>
                <div v-if="selLog?.loading" class="quiet">读取中…</div>
                <div v-else-if="selLog?.commits?.length" class="commits">
                  <div v-for="c in selLog.commits" :key="c.hash" class="commit-row">
                    <span class="mono chash">{{ c.hash }}</span>
                    <span class="csub grow">{{ c.subject }}</span>
                    <span class="tiny">{{ c.author }} · {{ ago(c.time) }}</span>
                  </div>
                </div>
                <p v-else class="quiet">暂无提交记录</p>
              </div>
            </section>

            <section v-else-if="sel && sel.kind === 'history'" class="panel detail">
              <div class="detail-fixed">
                <div class="detail-head">
                  <div class="grow">
                    <h3>{{ sel.task.title }}</h3>
                    <span class="mono tiny">{{ sel.task.id }}</span>
                  </div>
                  <span class="pill" :class="statusOf(sel.task.status).cls">{{ statusOf(sel.task.status).label }}</span>
                </div>
                <div v-if="!DONE_STATUSES.includes(sel.task.status)" class="row ops">
                  <button
                    class="btn btn-tonal"
                    :disabled="completing === (sel.task.branch || sel.task.id)"
                    title="系统未识别完成时，手动把任务标记为已完成"
                    @click="markCompleteTask(sel.task)"
                  >
                    <span
                      class="msr"
                      :class="{ 'spin-icon': completing === (sel.task.branch || sel.task.id) }"
                      aria-hidden="true"
                    >{{ completing === (sel.task.branch || sel.task.id) ? "progress_activity" : "task_alt" }}</span>
                    {{ completing === (sel.task.branch || sel.task.id) ? "标记中" : "标记完成" }}
                  </button>
                </div>
              </div>
              <div class="detail-scroll scroll-y">
                <p class="goal">{{ sel.task.goal }}</p>
                <div class="meta-grid">
                  <div><span class="mk">分支</span><span class="mv mono">{{ sel.task.branch }}</span></div>
                  <div v-if="sel.task.model"><span class="mk">模型</span><span class="mv mono">{{ sel.task.model }}</span></div>
                  <div v-if="sel.task.worktree"><span class="mk">Worktree</span><span class="mv mono">{{ sel.task.worktree }}</span></div>
                  <div v-if="sel.task.note"><span class="mk">备注</span><span class="mv">{{ sel.task.note }}</span></div>
                  <div><span class="mk">更新时间</span><span class="mv">{{ ago(sel.task.updated_at) }}</span></div>
                </div>
                <div class="group-label"><span>分支提交历史</span></div>
                <div v-if="selLog?.loading" class="quiet">读取中…</div>
                <div v-else-if="selLog?.commits?.length" class="commits">
                  <div v-for="c in selLog.commits" :key="c.hash" class="commit-row">
                    <span class="mono chash">{{ c.hash }}</span>
                    <span class="csub grow">{{ c.subject }}</span>
                    <span class="tiny">{{ c.author }} · {{ ago(c.time) }}</span>
                  </div>
                </div>
                <p v-else class="quiet">分支已清理</p>
              </div>
            </section>

            <div v-else class="empty-card">
              <p class="empty-title">选择一个分支</p>
            </div>
          </div>
        </div>
      </template>
    </template>

    <section v-else class="empty-card">
      <p class="empty-title">正在扫描…</p>
    </section>

    <ModalDialog
      v-if="confirmDel"
      title="删除分支"
      :subtitle="confirmDel.branch"
      :width="480"
      @close="confirmDel = null"
    >
      <p class="tiny">
        <template v-if="taskFor(confirmDel.branch)">
          关联任务「{{ taskFor(confirmDel.branch).title }}」会标记为已终止。
        </template>
        强制删除会丢失未合并的提交。
      </p>
      <template #foot>
        <button class="btn btn-ghost" @click="confirmDel = null">取消</button>
        <button class="btn btn-tonal" @click="removeBranch(false)">安全删除</button>
        <button class="btn btn-primary" @click="removeBranch(true)">强制删除</button>
      </template>
    </ModalDialog>
  </div>
</template>

<style scoped>
.br-page {
  max-width: 1020px;
}

/* 固定布局：页头、统计、筛选与左侧列表不动，右侧详情像弹窗一样固定头部与操作，只滚动正文 */
.br-page.fixed-layout {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding-bottom: 24px;
}

.br-page.fixed-layout > * {
  flex: none;
}

.br-page.fixed-layout > .br-split {
  flex: 1 1 0;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  align-items: stretch;
  overflow: hidden;
}

.br-page.fixed-layout .br-list {
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
}

.br-page.fixed-layout .detail-col {
  min-height: 0;
  height: 100%;
  max-height: 100%;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

.br-page.fixed-layout .detail {
  flex: 1 1 0;
  min-height: 0;
  height: auto;
  max-height: 100%;
}

.br-page.fixed-layout .detail-fixed {
  border-bottom: 1px solid var(--outline-variant);
}

.br-page.fixed-layout .detail-scroll {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

@media (max-width: 860px) {
  .br-page.fixed-layout {
    height: auto;
    display: block;
    overflow: visible;
  }

  .br-page.fixed-layout > .br-split {
    grid-template-rows: none;
    overflow: visible;
  }

  .br-page.fixed-layout .br-list,
  .br-page.fixed-layout .detail-col {
    height: auto;
    max-height: none;
    overflow: visible;
  }

  .br-page.fixed-layout .detail {
    flex: none;
    height: auto;
  }

  .br-page.fixed-layout .detail-scroll {
    overflow: visible;
  }
}

.ops {
  gap: 8px;
  flex-wrap: wrap;
}

.op-hint {
  margin: 0;
}

.filter-row {
  margin: 14px 0 12px;
}

.br-split {
  display: grid;
  grid-template-columns: 280px minmax(0, 1fr);
  gap: 14px;
  align-items: start;
  min-height: 0;
}

@media (max-width: 860px) {
  .br-split {
    grid-template-columns: 1fr;
  }
}

.br-list {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.br-section {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.br-sec-head {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 4px;
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
}

.br-sec-count {
  font-size: 11px;
  font-weight: 500;
  opacity: 0.75;
}

.ttl {
  font-size: 13px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.br-split .item-btn .ttl.mono {
  max-width: 150px;
}

.tmeta {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--on-surface-variant);
  min-width: 0;
}

.tmeta > span:not(.grow) {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.detail {
  display: flex;
  flex-direction: column;
  gap: 0;
  padding: 0;
  overflow: hidden;
}

.detail-fixed {
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 18px 20px 14px;
}

.detail-scroll {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 20px 20px;
}

.detail-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.detail-head h3 {
  margin: 0;
  font-size: 18px;
  line-height: 26px;
  font-weight: 600;
  word-break: break-all;
}

.goal {
  margin: 0;
  font-size: 13px;
  line-height: 20px;
  color: var(--on-surface-variant);
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}

.meta-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 14px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.meta-grid > div {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.mk {
  font-size: 11px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.mv {
  font-size: 12.5px;
  line-height: 18px;
  word-break: break-word;
  min-width: 0;
}

.task-line {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
}

.task-line b {
  font-weight: 600;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.gates {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.gate {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  font-size: 13px;
}

.gk {
  width: 72px;
  flex: none;
  color: var(--on-surface-variant);
}

.pill.wait {
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
}

.commits {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.commit-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 10px;
  border-radius: var(--r-md);
  font-size: 12.5px;
  min-width: 0;
}

.commit-row:hover {
  background: var(--surface-container-lowest);
}

.chash {
  flex: none;
  font-size: 12px;
  color: var(--primary);
  user-select: text;
}

.csub {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.group-label {
  margin: 2px 2px 0;
}

.spin-icon {
  animation: spin 1s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
