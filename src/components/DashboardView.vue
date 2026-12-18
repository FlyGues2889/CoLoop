<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const agents = ref([]);
const projects = ref([]);
const project = ref(null);
const tasks = ref([]);
const sessions = ref([]);
const stats = ref({ allow: 0, deny: 0, total: 0 });
const loading = ref(false);
const error = ref("");

const NAMES = { opencode: "OpenCode", workbuddy: "WorkBuddy Code", dsh: "DSH" };

const okCount = computed(() => agents.value.filter((a) => a.ok === true).length);
const installed = computed(() => agents.value.filter((a) => a.exists).length);
const reviewCount = computed(
  () => tasks.value.filter((t) => t.status === "review").length
);
const runningCount = computed(
  () => tasks.value.filter((t) => t.status === "running").length
);
const taskBranches = computed(
  () => (project.value?.branches || []).filter((b) => b.name.startsWith("task/")).length
);

function agentState(a) {
  if (!a.exists) return { cls: "neutral", text: "未安装" };
  if (a.ok === true) return { cls: "ok", text: "可控" };
  if (a.ok === false) return { cls: "bad", text: "未通过" };
  return { cls: "neutral", text: "未自检" };
}

function ago(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return String(ts);
  const diff = Math.max(0, Math.floor((Date.now() - d.getTime()) / 1000));
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  return d.toLocaleDateString("zh-CN");
}

function size(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}

async function load() {
  loading.value = true;
  error.value = "";
  try {
    const [ag, pr, ses, st] = await Promise.all([
      invoke("list_agents"),
      invoke("projects_list"),
      invoke("audit_sessions", { limit: 6 }),
      invoke("audit_stats"),
    ]);
    agents.value = ag;
    projects.value = pr;
    sessions.value = ses;
    stats.value = st;
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) {}
    const pick =
      pr.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) || pr[0];
    if (pick) {
      project.value = await invoke("project_open", { root: pick.root });
      tasks.value = await invoke("tasks_list", { root: project.value.root });
    } else {
      project.value = null;
      tasks.value = [];
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

onMounted(load);
</script>

<template>
  <div class="page dash-page">
    <header class="page-head">
      <div>
        <h1>总览</h1>
        <p class="sub">本地状态一屏可见：Agent、项目、任务与裁决</p>
      </div>
      <button class="btn btn-tonal" :disabled="loading" @click="load">
        {{ loading ? "刷新中…" : "刷新" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="stats">
      <button class="stat" @click="go('agents')">
        <span class="num">{{ okCount }}<span class="den">/{{ agents.length || 3 }}</span></span>
        <span class="lab">可控 Agent</span>
      </button>
      <button class="stat" @click="go('projects')">
        <span class="num">{{ projects.length }}</span>
        <span class="lab">已接入项目</span>
      </button>
      <button class="stat" @click="go('tasks')">
        <span class="num">{{ tasks.length }}</span>
        <span class="lab">
          任务 · {{ reviewCount }} 待审查<span v-if="runningCount"> · {{ runningCount }} 执行中</span>
        </span>
      </button>
      <button class="stat" @click="go('security')">
        <span class="num">{{ stats.total }}</span>
        <span class="lab">裁决 · 放行 {{ stats.allow }} / 拒绝 {{ stats.deny }}</span>
      </button>
    </div>

    <div class="cols">
      <!-- 当前项目 -->
      <section class="panel">
        <div class="panel-head">
          <h3 class="panel-title">当前项目</h3>
          <button class="link" @click="go('projects')">打开地图</button>
        </div>
        <template v-if="project">
          <div class="proj-name">{{ project.name }}</div>
          <div class="proj-path mono">{{ project.root }}</div>
          <div class="chips" style="margin-top: 10px">
            <span v-if="project.is_git" class="pill accent mono">{{ project.branch || "无分支" }}</span>
            <span v-else class="pill neutral">非 Git 仓库</span>
            <span v-if="project.dirty_total" class="pill warn">{{ project.dirty_total }} 处未提交</span>
            <span v-if="taskBranches" class="pill ok">{{ taskBranches }} 个任务分支</span>
          </div>
          <div class="mini-stats">
            <div><b>{{ project.sectors.length }}</b><span>板块</span></div>
            <div><b>{{ project.total_files }}</b><span>文件</span></div>
            <div><b>{{ size(project.total_bytes) }}</b><span>体积</span></div>
          </div>
        </template>
        <div v-else class="none">
          <p>还没有接入项目。</p>
          <button class="btn btn-primary btn-sm" @click="go('projects')">接入第一个项目</button>
        </div>
      </section>

      <!-- Agent -->
      <section class="panel">
        <div class="panel-head">
          <h3 class="panel-title">Agent</h3>
          <button class="link" @click="go('agents')">管理</button>
        </div>
        <div class="rows">
          <button v-for="a in agents" :key="a.id" class="kv-row rowbtn" @click="go('agents')">
            <span class="glyph" aria-hidden="true">{{ a.display.slice(0, 1) }}</span>
            <span class="grow">
              <span class="aname">{{ a.display }}</span>
              <span class="tiny" v-if="a.checked_at"> · {{ ago(a.checked_at) }}</span>
              <span class="tiny" v-else> · 未自检</span>
            </span>
            <span class="pill" :class="agentState(a).cls">{{ agentState(a).text }}</span>
          </button>
        </div>
        <p class="foot-note">已安装 {{ installed }} / {{ agents.length }}，安全自检通过的才允许派发。</p>
      </section>
    </div>

    <!-- 最近记录 -->
    <section class="panel" style="margin-top: 12px">
      <div class="panel-head">
        <h3 class="panel-title">最近活动</h3>
        <button class="link" @click="go('activity')">全部事件流</button>
      </div>
      <p v-if="!sessions.length" class="none-line">还没有派发记录。到「任务」页创建一个任务并派发。</p>
      <div v-else class="rows">
        <button
          v-for="s in sessions"
          :key="s.session_id"
          class="kv-row rowbtn"
          @click="go('activity')"
        >
          <span class="sagent">{{ NAMES[s.agent] || s.agent }}</span>
          <span class="sid mono">{{ s.session_id.slice(0, 8) }}…</span>
          <span class="grow"></span>
          <span class="pill" :class="s.verdict_count ? 'accent' : 'neutral'">
            {{ s.verdict_count }} 条裁决
          </span>
          <span class="tiny">{{ ago(s.last_at) }}</span>
        </button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.dash-page {
  max-width: 960px;
}

.stats {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 10px;
}

.stat {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 3px;
  padding: 14px 16px;
  border: none;
  border-radius: 14px;
  background: var(--surface);
  color: var(--text);
  text-align: left;
  transition: background 0.15s ease;
}

.stat:hover {
  background: var(--surface-2);
}

.stat .num {
  font-size: 22px;
  font-weight: 650;
  letter-spacing: -0.02em;
  line-height: 1.2;
}

.stat .den {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-3);
  margin-left: 2px;
}

.stat .lab {
  font-size: 11.5px;
  color: var(--text-2);
}

.cols {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
  margin-top: 12px;
}

@media (max-width: 860px) {
  .stats {
    grid-template-columns: repeat(2, 1fr);
  }
  .cols {
    grid-template-columns: 1fr;
  }
}

.panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}

.panel-head .panel-title {
  margin: 0;
}

.link {
  border: none;
  background: transparent;
  padding: 4px 8px;
  border-radius: 7px;
  color: var(--accent-text);
  font-size: 12px;
  font-weight: 550;
}

.link:hover {
  background: var(--accent-soft);
}

.proj-name {
  font-size: 17px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.proj-path {
  margin-top: 2px;
  font-size: 11.5px;
  color: var(--text-2);
  word-break: break-all;
  user-select: text;
}

.mini-stats {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 8px;
  margin-top: 14px;
}

.mini-stats > div {
  background: var(--bg);
  border-radius: 10px;
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.mini-stats b {
  font-size: 16px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.mini-stats span {
  font-size: 11px;
  color: var(--text-2);
}

.none {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 10px;
  padding: 8px 2px;
  font-size: 12.5px;
  color: var(--text-2);
}

.none p {
  margin: 0;
}

.none-line {
  margin: 0;
  font-size: 12.5px;
  color: var(--text-2);
}

.rows {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.rowbtn {
  width: 100%;
  border: none;
  background: transparent;
  color: var(--text);
  text-align: left;
  cursor: default;
}

.glyph {
  width: 24px;
  height: 24px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 7px;
  background: var(--bg);
  color: var(--text-2);
  font-size: 12px;
  font-weight: 650;
}

.aname {
  font-size: 13px;
  font-weight: 550;
}

.foot-note {
  margin: 10px 0 0;
  font-size: 11.5px;
  color: var(--text-3);
}

.sagent {
  font-size: 13px;
  font-weight: 550;
  flex: none;
}

.sid {
  font-size: 11.5px;
  color: var(--text-3);
  flex: none;
}
</style>
