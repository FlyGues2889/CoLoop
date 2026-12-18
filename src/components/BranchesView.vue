<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const proj = inject("project");
const go = inject("go", () => {});

const info = ref(null);
const tasks = ref([]);
const pre = ref({});
const merging = ref(null);
const flash = ref("");
const error = ref("");
const loading = ref(false);
const firstLoad = ref(true);

const taskBranches = computed(() => (info.value?.branches || []).filter((b) => b.name.startsWith("task/")));
const otherBranches = computed(() => (info.value?.branches || []).filter((b) => !b.name.startsWith("task/")));
const worktreeCount = computed(() => (info.value?.branches || []).filter((b) => b.worktree).length);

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
  return { cls: "neutral", text: "未配置 · 跳过" };
}

function canMerge(branch) {
  const t = taskFor(branch);
  const p = pre.value[branch];
  if (!t || t.status !== "review" || !p || p.loading) return false;
  return p.clean === true && gateAcceptance(branch).cls === "ok";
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

async function precheckAll() {
  const root = proj.root;
  for (const b of info.value?.branches || []) {
    await precheckOne(b.name, root);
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
    if (info.value.is_git) await precheckAll();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
    firstLoad.value = false;
  }
}

async function doMerge(branch) {
  const t = taskFor(branch);
  if (!t || merging.value) return;
  error.value = "";
  flash.value = "";
  merging.value = branch;
  try {
    const res = await invoke("task_merge", { root: proj.root, id: t.id });
    flash.value = res.merge.message;
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    merging.value = null;
  }
}

watch(
  () => proj.root,
  () => {
    flash.value = "";
    refresh();
  },
  { immediate: true }
);
</script>

<template>
  <div class="page br-page">
    <header class="page-head">
      <h1>分支</h1>
      <div v-if="proj.root" class="page-actions">
        <button class="btn btn-tonal" :disabled="loading" @click="refresh(true)">
          {{ loading ? "预检中" : "重新预检" }}
        </button>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>
    <p v-if="flash" class="flash">{{ flash }}</p>

    <div v-if="!proj.root" class="empty-card">
      <p class="empty-title">还没有项目</p>
      <p class="empty-sub">从左上角选择或添加项目</p>
      <div class="empty-actions">
        <button class="btn btn-primary" @click="go('map')">去地图</button>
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
          <div class="stat"><span class="num">{{ info.dirty_total }}</span><span class="lab">未提交</span></div>
        </div>

        <!-- 任务分支：门槛 + 合并 -->
        <template v-if="taskBranches.length">
          <div class="group-label"><span>待审查</span></div>
          <div class="stack">
            <section v-for="b in taskBranches" :key="b.name" class="panel tcard">
              <div class="row wrap">
                <span class="mono bname">{{ b.name }}</span>
                <span v-if="b.ahead" class="pill neutral">领先 {{ b.ahead }}</span>
                <span v-if="b.changed" class="pill neutral">改 {{ b.changed }} 文件</span>
                <span class="grow"></span>
                <span class="tiny">{{ ago(b.time) }}</span>
              </div>
              <div class="subj">{{ b.subject || "无提交" }}</div>

              <div class="gates">
                <div class="gate"><span class="gk">无冲突</span><span class="pill" :class="gatePre(b.name).cls">{{ gatePre(b.name).text }}</span></div>
                <div class="gate"><span class="gk">验收标准</span><span class="pill" :class="gateAcceptance(b.name).cls">{{ gateAcceptance(b.name).text }}</span></div>
                <div class="gate"><span class="gk">测试通过</span><span class="pill" :class="gateTest().cls">{{ gateTest().text }}</span></div>
              </div>

              <div class="row">
                <button class="btn btn-primary" :disabled="!canMerge(b.name) || !!merging" @click="doMerge(b.name)">
                  {{ merging === b.name ? "合并中" : "合并到主分支" }}
                </button>
                <span class="tiny">{{ taskFor(b.name) ? taskFor(b.name).title : "未关联任务" }}</span>
              </div>
            </section>
          </div>
        </template>

        <!-- 其他分支 -->
        <template v-if="otherBranches.length">
          <div class="group-label"><span>其他分支</span></div>
          <section class="panel list-panel">
            <div v-for="b in otherBranches" :key="b.name" class="brow-wrap">
              <div class="brow">
                <span class="pill" :class="b.name === info.branch ? 'accent' : 'neutral'">
                  {{ b.name === info.branch ? "当前" : "分支" }}
                </span>
                <span class="mono bname">{{ b.name }}</span>
                <span v-if="b.ahead" class="tiny">领先 {{ b.ahead }}</span>
                <span v-if="b.changed" class="tiny">改 {{ b.changed }} 文件</span>
                <span class="bsub grow">{{ b.subject || "无提交" }}</span>
                <span class="tiny">{{ ago(b.time) }}</span>
                <button
                  class="btn btn-tonal btn-sm"
                  :disabled="pre[b.name]?.loading || b.name === info.branch"
                  :title="b.name === info.branch ? '当前分支' : ''"
                  @click="precheckOne(b.name, proj.root)"
                >
                  {{ pre[b.name]?.loading ? "预检中" : "冲突预检" }}
                </button>
              </div>
              <div v-if="b.worktree" class="wt mono">{{ b.worktree }}</div>
              <div v-if="pre[b.name] && !pre[b.name].loading" class="preres">
                <span class="pill" :class="gatePre(b.name).cls">{{ gatePre(b.name).text }}</span>
                <span v-if="pre[b.name].message && pre[b.name].clean" class="tiny">{{ pre[b.name].message }}</span>
              </div>
            </div>
          </section>
        </template>

        <p v-if="!info.branches.length && !loading" class="quiet" style="margin-top: 16px">还没有分支</p>
      </template>
    </template>

    <section v-else class="empty-card">
      <p class="empty-title">正在扫描…</p>
    </section>
  </div>
</template>

<style scoped>
.br-page {
  max-width: 960px;
}

.wrap {
  flex-wrap: wrap;
}

.tcard {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.bname {
  font-size: 13.5px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 300px;
  user-select: text;
}

.subj {
  font-size: 13px;
  color: var(--on-surface-variant);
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

.list-panel {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px;
}

.brow-wrap {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 4px 0;
}

.brow {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 8px;
  border-radius: var(--r-md);
  min-width: 0;
}

.brow:hover {
  background: var(--surface-container-high);
}

.bsub {
  color: var(--on-surface-variant);
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.wt {
  padding: 0 8px;
  font-size: 12px;
  color: var(--on-surface-variant);
  word-break: break-all;
  user-select: text;
}

.preres {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px;
  flex-wrap: wrap;
}
</style>
