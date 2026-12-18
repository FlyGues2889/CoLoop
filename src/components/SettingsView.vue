<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const proj = inject("project");
const go = inject("go", () => {});

const agents = ref([]);
const paths = ref(null);
const pinfo = ref(null);
const tasks = ref([]);
const sessionCount = ref(0);
const askTimeout = ref(60);
const savedHint = ref("");
const inited = ref("");
const error = ref("");
const loading = ref(false);

const installed = computed(() => agents.value.filter((a) => a.exists));
const okAgents = computed(() => agents.value.filter((a) => a.ok === true));
const executed = computed(() => tasks.value.some((t) => t.status !== "draft") || sessionCount.value > 0);

const steps = computed(() => [
  {
    n: 1,
    title: "扫描本机 Agent",
    desc: installed.value.length ? `${installed.value.length}/${agents.value.length} 已安装` : "未发现 Agent",
    done: installed.value.length > 0,
    action: "去 Agent",
    tab: "agents",
  },
  {
    n: 2,
    title: "安全自检",
    desc: okAgents.value.length ? `${okAgents.value.length} 个可控` : "还没有通过自检的 Agent",
    done: okAgents.value.length > 0,
    action: "去自检",
    tab: "agents",
  },
  {
    n: 3,
    title: "项目接入",
    desc: proj.projects.length ? `${proj.projects.length} 个项目` : "未接入项目",
    done: proj.projects.length > 0,
    action: "去地图",
    tab: "map",
  },
  {
    n: 4,
    title: "安全策略",
    desc: pinfo.value?.exists ? "使用项目策略文件" : "使用内置默认策略",
    done: !!pinfo.value?.exists,
    action: pinfo.value?.exists ? "去安全" : "",
    tab: "agents",
  },
  {
    n: 5,
    title: "跑通任务",
    desc: executed.value ? "已有执行记录" : "还没有执行记录",
    done: executed.value,
    action: "去任务",
    tab: "tasks",
  },
]);

const doneCount = computed(() => steps.value.filter((s) => s.done).length);

async function loadProject(r) {
  pinfo.value = null;
  tasks.value = [];
  sessionCount.value = 0;
  if (!r) {
    try {
      paths.value = await invoke("app_paths", { root: null });
    } catch (_) {}
    return;
  }
  try {
    pinfo.value = await invoke("policy_info", { root: r });
    tasks.value = await invoke("tasks_list", { root: r });
    const sessions = await invoke("audit_sessions", { limit: 1 });
    sessionCount.value = sessions.length;
    paths.value = await invoke("app_paths", { root: r });
  } catch (_) {}
}

async function load() {
  loading.value = true;
  error.value = "";
  try {
    agents.value = await invoke("list_agents");
    paths.value = await invoke("app_paths", { root: proj.root || null });
    const v = Number(localStorage.getItem("coloop.askTimeout") || 60);
    if (v >= 10 && v <= 600) askTimeout.value = v;
    await loadProject(proj.root);
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

function saveTimeout() {
  const v = Math.min(600, Math.max(10, Number(askTimeout.value) || 60));
  askTimeout.value = v;
  try {
    localStorage.setItem("coloop.askTimeout", String(v));
  } catch (_) {}
  savedHint.value = `已保存 · ${v} 秒`;
  setTimeout(() => (savedHint.value = ""), 2200);
}

async function initPolicy() {
  if (!proj.root) return;
  error.value = "";
  try {
    const p = await invoke("policy_init", { root: proj.root });
    inited.value = `已生成 ${p}`;
    pinfo.value = await invoke("policy_info", { root: proj.root });
  } catch (e) {
    error.value = String(e);
  }
}

watch(() => proj.root, (r) => loadProject(r));
onMounted(load);
</script>

<template>
  <div class="page set-page">
    <header class="page-head">
      <h1>设置</h1>
      <button class="btn btn-tonal" :disabled="loading" @click="load">
        <span class="msr" aria-hidden="true">refresh</span>刷新
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <!-- 接入 -->
    <div class="group-label">
      <span>接入</span>
      <span class="tiny">{{ doneCount }}/{{ steps.length }}</span>
    </div>
    <section class="panel setup-panel">
      <div class="track" role="progressbar" :aria-valuenow="doneCount" aria-valuemin="0" :aria-valuemax="steps.length">
        <span class="fill" :style="{ width: (doneCount / steps.length) * 100 + '%' }"></span>
      </div>
      <div v-for="s in steps" :key="s.n" class="step">
        <span class="no" :class="{ done: s.done }" aria-hidden="true">
          <span v-if="s.done" class="msr-fill step-check" aria-hidden="true">check</span>
          <template v-else>{{ s.n }}</template>
        </span>
        <div class="grow">
          <div class="srow">
            <b class="stitle">{{ s.title }}</b>
            <span class="tiny">{{ s.desc }}</span>
          </div>
          <p v-if="inited && s.n === 4" class="tiny ok-text">{{ inited }}</p>
        </div>
        <button v-if="s.n === 4 && !s.done && proj.root" class="btn btn-tonal btn-sm" @click="initPolicy">
          <span class="msr" aria-hidden="true">description</span>生成策略模板
        </button>
        <button v-else-if="s.action" class="btn btn-ghost btn-sm" @click="go(s.tab)">
          {{ s.action }}<span class="msr" aria-hidden="true">chevron_right</span>
        </button>
      </div>
    </section>

    <!-- 行为 -->
    <div class="group-label"><span>行为</span></div>
    <section class="panel set-panel">
      <div class="row wrap">
        <div class="grow">
          <b class="rowtitle">权限确认超时</b>
          <p class="desc">超时自动拒绝，范围 10–600 秒</p>
        </div>
        <input v-model.number="askTimeout" class="input num" type="number" min="10" max="600" aria-label="权限确认超时秒数" />
        <span class="tiny">秒</span>
        <button class="btn btn-tonal btn-sm" @click="saveTimeout">
          <span class="msr" aria-hidden="true">save</span>保存
        </button>
      </div>
      <p v-if="savedHint" class="flash" style="margin: 0">{{ savedHint }}</p>
    </section>

    <!-- Agent -->
    <div class="group-label"><span>Agent</span></div>
    <section class="panel set-panel">
      <div v-for="a in agents" :key="a.id" class="agent">
        <div class="row wrap">
          <b class="rowtitle">{{ a.display }}</b>
          <span class="pill" :class="a.exists ? 'ok' : 'bad'">{{ a.exists ? "已安装" : "未安装" }}</span>
          <span v-if="a.model" class="pill neutral mono">{{ a.model }}</span>
        </div>
        <div class="kv"><span class="k">可执行</span><span class="v mono">{{ a.bin }}</span></div>
        <div class="kv"><span class="k">参数</span><span class="v mono">{{ a.args.join(" ") || "—" }}</span></div>
      </div>
    </section>

    <!-- 存储 -->
    <div class="group-label"><span>存储</span></div>
    <section v-if="paths" class="panel set-panel">
      <div class="kv"><span class="k">审计库</span><span class="v mono">{{ paths.audit_db }}</span></div>
      <div class="kv"><span class="k">自检记录</span><span class="v mono">{{ paths.checks_dir }}</span></div>
      <div class="kv"><span class="k">项目注册表</span><span class="v mono">{{ paths.projects_file }}</span></div>
      <div class="kv"><span class="k">隔离目录</span><span class="v mono">{{ paths.worktrees_dir || "选择项目后显示" }}</span></div>
      <div class="kv"><span class="k">受管配置</span><span class="v mono">{{ paths.managed_dir }}</span></div>
      <div class="kv"><span class="k">探测工作区</span><span class="v mono">{{ paths.probe_dir }}</span></div>
      <div class="kv"><span class="k">自检工作区</span><span class="v mono">{{ paths.check_dir }}</span></div>
    </section>

    <p class="about tiny">CoLoop v0.1.0</p>
  </div>
</template>

<style scoped>
.set-page {
  max-width: 860px;
}

.setup-panel {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.track {
  height: 6px;
  border-radius: var(--r-full);
  background: var(--surface-container-highest);
  overflow: hidden;
  margin-bottom: 8px;
}

.fill {
  display: block;
  height: 100%;
  border-radius: var(--r-full);
  background: var(--primary);
  transition: width var(--dur-spatial) var(--ease-spatial);
}

.step {
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  padding: 4px 6px;
  border-radius: var(--r-lg);
  transition: background var(--dur-effects) var(--ease-effects);
}

.step:hover {
  background: var(--surface-container-high);
}

.no {
  width: 28px;
  height: 28px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 50%;
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
  font-size: 12px;
  font-weight: 600;
}

.no.done {
  background: var(--primary);
  color: var(--on-primary);
}

.srow {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 4px 10px;
}

.stitle {
  font-size: 14px;
  font-weight: 600;
}

.ok-text {
  margin: 2px 0 0;
  color: var(--tertiary);
  word-break: break-all;
}

.set-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.wrap {
  flex-wrap: wrap;
}

.rowtitle {
  font-size: 14px;
  font-weight: 600;
}

.desc {
  margin: 2px 0 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.num {
  width: 84px;
  flex: none;
  text-align: right;
}

.agent {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.kv {
  display: grid;
  grid-template-columns: 78px 1fr;
  gap: 10px;
  font-size: 12.5px;
}

.kv .k {
  color: var(--on-surface-variant);
}

.kv .v {
  color: var(--on-surface);
  word-break: break-all;
  user-select: text;
}

.about {
  margin: 24px 4px 0;
}

.step-check {
  font-size: 15px;
}
</style>
