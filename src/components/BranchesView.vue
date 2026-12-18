<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const projects = ref([]);
const root = ref("");
const info = ref(null);
const error = ref("");
const loading = ref(false);
const pre = ref({}); // branch -> { loading, clean, conflicts, message }

const taskBranches = computed(() => (info.value?.branches || []).filter((b) => b.name.startsWith("task/")));
const worktrees = computed(() => (info.value?.branches || []).filter((b) => b.worktree));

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

async function open(r) {
  error.value = "";
  loading.value = true;
  pre.value = {};
  try {
    root.value = r;
    info.value = await invoke("project_open", { root: r });
    root.value = info.value.root;
    try {
      localStorage.setItem("coloop.lastProject", root.value);
    } catch (_) {}
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function check(b) {
  pre.value = { ...pre.value, [b]: { loading: true } };
  try {
    const res = await invoke("branch_check", { root: root.value, branch: b });
    pre.value = { ...pre.value, [b]: { loading: false, clean: res.clean, conflicts: res.conflicts, message: res.message } };
  } catch (e) {
    pre.value = { ...pre.value, [b]: { loading: false, clean: false, conflicts: [], message: String(e) } };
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
    if (pick) await open(pick.root);
  } catch (e) {
    error.value = String(e);
  }
});
</script>

<template>
  <div class="page branches-page">
    <header class="page-head">
      <div>
        <h1>分支</h1>
        <p class="sub">一任务一分支：task/&lt;板块&gt;/&lt;任务&gt;，独立 worktree，合并前做冲突预检</p>
      </div>
      <button class="btn btn-tonal" :disabled="loading || !root" @click="open(root)">
        {{ loading ? "扫描中…" : "刷新" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div v-if="projects.length" class="chips" style="margin-bottom: 12px">
      <button
        v-for="p in projects"
        :key="p.root"
        class="chip-btn"
        :class="{ on: info && p.root === info.root }"
        :disabled="loading"
        @click="open(p.root)"
      >
        {{ p.name }}
      </button>
    </div>

    <div v-if="!info" class="empty-card">
      <p class="empty-title">还没有接入项目</p>
      <p class="empty-sub">先到「项目」页扫描一个本地仓库，分支页会显示它的所有分支与 worktree。</p>
      <button class="btn btn-primary" style="margin-top: 14px" @click="go('projects')">去项目页</button>
    </div>

    <div v-else-if="!info.is_git" class="empty-card">
      <p class="empty-title">{{ info.name }} 还不是 Git 仓库</p>
      <p class="empty-sub">
        任务分支、worktree 与冲突预检都建立在 Git 之上。在项目目录执行
        <code>git init</code> 并完成首次提交后，点右上角「刷新」即可。
      </p>
    </div>

    <template v-else>
      <div class="stats">
        <div class="stat"><span class="num">{{ info.branches.length }}</span><span class="lab">本地分支</span></div>
        <div class="stat"><span class="num">{{ taskBranches.length }}</span><span class="lab">任务分支</span></div>
        <div class="stat"><span class="num">{{ worktrees.length }}</span><span class="lab">Worktree</span></div>
        <div class="stat"><span class="num">{{ info.dirty_total }}</span><span class="lab">主工作区未提交</span></div>
      </div>

      <div class="group-label">
        <span>本地分支</span>
        <span class="tiny">主分支 {{ info.main_branch || "—" }}</span>
      </div>
      <section class="panel list-panel">
        <div v-for="b in info.branches" :key="b.name" class="branch">
          <div class="branch-main">
            <span class="pill" :class="b.name === info.branch ? 'accent' : b.name.startsWith('task/') ? 'ok' : 'neutral'">
              {{ b.name === info.branch ? "当前" : b.name.startsWith("task/") ? "任务" : "分支" }}
            </span>
            <span class="mono bname">{{ b.name }}</span>
            <span v-if="b.ahead" class="pill neutral">领先 {{ b.ahead }}</span>
            <span v-if="b.changed" class="pill neutral">改 {{ b.changed }} 文件</span>
            <span class="bsub grow">{{ b.subject || "（无提交）" }}</span>
            <span class="tiny">{{ ago(b.time) }}</span>
            <button
              class="btn btn-tonal btn-sm"
              :disabled="pre[b.name]?.loading || b.name === info.branch"
              :title="b.name === info.branch ? '当前分支无需预检' : '与主分支做 merge-tree 冲突预检'"
              @click="check(b.name)"
            >
              {{ pre[b.name]?.loading ? "预检中…" : "冲突预检" }}
            </button>
          </div>
          <div v-if="b.worktree" class="wt mono">worktree {{ b.worktree }}</div>
          <div v-if="pre[b.name] && !pre[b.name].loading" class="preres" :class="pre[b.name].clean ? 'ok' : 'bad'">
            <span class="pill" :class="pre[b.name].clean ? 'ok' : 'bad'">
              {{ pre[b.name].clean ? "无冲突" : "有冲突" }}
            </span>
            <span class="grow">{{ pre[b.name].message }}</span>
            <span v-if="pre[b.name].conflicts?.length" class="mono conflicts">
              {{ pre[b.name].conflicts.join("  ·  ") }}
            </span>
          </div>
        </div>
      </section>

      <template v-if="worktrees.length">
        <div class="group-label"><span>Worktree</span></div>
        <section class="panel list-panel">
          <div v-for="b in worktrees" :key="b.name" class="wt-row">
            <span class="mono bname">{{ b.name }}</span>
            <span class="grow"></span>
            <span class="mono wtpath">{{ b.worktree }}</span>
          </div>
        </section>
      </template>
    </template>
  </div>
</template>

<style scoped>
.branches-page {
  max-width: 960px;
}

.stats {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 10px;
}

.stat {
  background: var(--surface);
  border-radius: 12px;
  padding: 12px 16px 13px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.stat .num {
  font-size: 20px;
  font-weight: 650;
  letter-spacing: -0.02em;
  line-height: 1.25;
}

.stat .lab {
  font-size: 11.5px;
  color: var(--text-2);
}

.group-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin: 22px 2px 9px;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-2);
}

.list-panel {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 12px;
}

.branch {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px 8px 6px;
  border-radius: 10px;
}

.branch:hover {
  background: var(--surface-2);
}

.branch-main {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.bname {
  font-size: 12.5px;
  font-weight: 600;
  flex: none;
  max-width: 240px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.bsub {
  color: var(--text-2);
  font-size: 12.5px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.wt {
  font-size: 11.5px;
  color: var(--text-3);
  padding-left: 2px;
  word-break: break-all;
  user-select: text;
}

.preres {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 2px;
  padding: 7px 10px;
  border-radius: 9px;
  font-size: 12px;
}

.preres.ok {
  background: var(--ok-soft);
  color: var(--ok);
}

.preres.bad {
  background: var(--bad-soft);
  color: var(--bad);
}

.conflicts {
  font-size: 11.5px;
  word-break: break-all;
  user-select: text;
}

.wt-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 8px;
  font-size: 12.5px;
}

.wtpath {
  color: var(--text-2);
  font-size: 11.5px;
  word-break: break-all;
  user-select: text;
}
</style>
