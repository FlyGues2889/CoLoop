<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const projects = ref([]);
const root = ref("");
const info = ref(null);
const tasks = ref([]);
const pre = ref({});
const merging = ref(null);
const flash = ref("");
const error = ref("");
const loading = ref(false);

const taskBranches = computed(() => (info.value?.branches || []).filter((b) => b.name.startsWith("task/")));

function taskFor(branch) {
  return tasks.value.find((t) => t.branch === branch) || null;
}

function gatePre(branch) {
  const p = pre.value[branch];
  if (!p) return { state: "wait", text: "预检中…" };
  if (p.loading) return { state: "wait", text: "预检中…" };
  if (p.error) return { state: "bad", text: p.error };
  return p.clean
    ? { state: "ok", text: "无冲突" }
    : { state: "bad", text: `冲突：${(p.conflicts || []).join("、") || p.message}` };
}

function gateAcceptance(branch) {
  const t = taskFor(branch);
  if (!t) return { state: "wait", text: "无关联任务" };
  if (!t.acceptance.length) return { state: "ok", text: "任务未列验收标准（视为通过）" };
  const done = t.acceptance.filter((a) => a.done).length;
  if (done === t.acceptance.length) return { state: "ok", text: `验收 ${done}/${t.acceptance.length} 全部勾选` };
  return { state: "wait", text: `验收 ${done}/${t.acceptance.length} 未完成` };
}

function gateTest() {
  return { state: "wait", text: "未配置测试命令（退化为前两条）" };
}

function canMerge(branch) {
  const t = taskFor(branch);
  const p = pre.value[branch];
  if (!t || t.status !== "review" || !p || p.loading) return false;
  const acc = gateAcceptance(branch);
  return p.clean === true && acc.state === "ok";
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

async function precheckAll() {
  for (const b of taskBranches.value) {
    pre.value = { ...pre.value, [b.name]: { loading: true } };
    try {
      const res = await invoke("branch_check", { root: root.value, branch: b.name });
      pre.value = { ...pre.value, [b.name]: { loading: false, clean: res.clean, conflicts: res.conflicts, message: res.message } };
    } catch (e) {
      pre.value = { ...pre.value, [b.name]: { loading: false, error: String(e) } };
    }
  }
}

async function refresh() {
  error.value = "";
  loading.value = true;
  try {
    info.value = await invoke("project_open", { root: root.value });
    tasks.value = await invoke("tasks_list", { root: root.value });
    pre.value = {};
    await precheckAll();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function doMerge(branch) {
  const t = taskFor(branch);
  if (!t || merging.value) return;
  error.value = "";
  flash.value = "";
  merging.value = branch;
  try {
    const res = await invoke("task_merge", { root: root.value, id: t.id });
    flash.value = res.merge.message;
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    merging.value = null;
  }
}

onMounted(async () => {
  try {
    projects.value = await invoke("projects_list");
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) {}
    const pick =
      projects.value.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) ||
      projects.value[0];
    if (pick) {
      root.value = pick.root;
      await refresh();
    }
  } catch (e) {
    error.value = String(e);
  }
});
</script>

<template>
  <div class="page merge-page">
    <header class="page-head">
      <div>
        <h1>合并</h1>
        <p class="sub">自动合并门槛：无冲突 + 验收标准逐条勾选 + 测试通过（未配置测试命令时退化为前两条）</p>
      </div>
      <button class="btn btn-tonal" :disabled="loading || !root" @click="refresh">
        {{ loading ? "预检中…" : "重新预检" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>
    <p v-if="flash" class="flash">{{ flash }}</p>

    <div v-if="!info" class="empty-card">
      <p class="empty-title">还没有可合并的项目</p>
      <p class="empty-sub">到「项目」页接入一个 Git 仓库，并在「任务」页派发任务后，任务分支会出现在这里。</p>
      <button class="btn btn-primary" style="margin-top: 14px" @click="go('projects')">去项目页</button>
    </div>

    <div v-else-if="!info.is_git" class="empty-card">
      <p class="empty-title">{{ info.name }} 还不是 Git 仓库</p>
      <p class="empty-sub">合并依赖任务分支。先在项目目录 <code>git init</code> 并完成首次提交。</p>
    </div>

    <div v-else-if="!taskBranches.length" class="empty-card">
      <p class="empty-title">没有待合并的任务分支</p>
      <p class="empty-sub">
        到「任务」页派发一个任务：CoLoop 会为它创建
        <code>task/&lt;板块&gt;/&lt;任务&gt;</code> 分支与独立 worktree。任务完成后会出现在这里接受裁决。
      </p>
      <button class="btn btn-primary" style="margin-top: 14px" @click="go('tasks')">去任务页</button>
    </div>

    <div v-else class="stack">
      <section v-for="b in taskBranches" :key="b.name" class="panel card">
        <div class="card-head">
          <span class="pill" :class="taskFor(b.name)?.status === 'merged' ? 'ok' : 'accent'">任务分支</span>
          <span class="mono bname">{{ b.name }}</span>
          <span v-if="b.ahead" class="pill neutral">领先 {{ b.ahead }}</span>
          <span v-if="b.changed" class="pill neutral">改 {{ b.changed }} 文件</span>
          <span class="grow"></span>
          <span class="tiny">{{ ago(b.time) }}</span>
        </div>
        <div class="subj">{{ b.subject || "（无提交）" }}</div>

        <div class="gates">
          <div class="gate">
            <span class="gk">① 无冲突</span>
            <span class="pill" :class="gatePre(b.name).state">{{ gatePre(b.name).text }}</span>
          </div>
          <div class="gate">
            <span class="gk">② 验收标准</span>
            <span class="pill" :class="gateAcceptance(b.name).state">{{ gateAcceptance(b.name).text }}</span>
          </div>
          <div class="gate">
            <span class="gk">③ 测试通过</span>
            <span class="pill" :class="gateTest().state">{{ gateTest().text }}</span>
          </div>
        </div>

        <div class="row">
          <button
            class="btn btn-primary"
            :disabled="!canMerge(b.name) || !!merging"
            @click="doMerge(b.name)"
          >
            {{ merging === b.name ? "合并中…" : "合并到主分支" }}
          </button>
          <span v-if="taskFor(b.name)" class="tiny">关联任务：{{ taskFor(b.name).title }}（{{ taskFor(b.name).status }}）</span>
          <span v-else class="tiny">没有关联任务书：只做了冲突预检，不能从这里合并</span>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.merge-page {
  max-width: 960px;
}

.flash {
  margin: 0 0 12px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--ok-soft);
  color: var(--ok);
  font-size: 12.5px;
}

.card {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.card-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.bname {
  font-size: 12.5px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.subj {
  font-size: 12.5px;
  color: var(--text-2);
}

.gates {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 11px 13px;
  border-radius: 11px;
  background: var(--bg);
}

.gate {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  font-size: 12.5px;
}

.gk {
  width: 82px;
  flex: none;
  color: var(--text-2);
}

.pill.wait {
  background: var(--surface-2);
  color: var(--text-2);
}
</style>
