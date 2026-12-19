<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import M3PageHeader from "./m3/M3PageHeader.vue";
import M3Button from "./m3/M3Button.vue";
import M3Card from "./m3/M3Card.vue";
import M3Pill from "./m3/M3Pill.vue";
import M3SectionLabel from "./m3/M3SectionLabel.vue";
import M3MetaList from "./m3/M3MetaList.vue";
import M3LoadingOverlay from "./m3/M3LoadingOverlay.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { useProjectMemory, DEFAULT_ASK_TIMEOUT_SECS } from "../composables/useProjectMemory.js";

const proj = inject("project");
const go = inject("go", () => {});

/* 权限确认超时跟着项目记忆走；没选项目时退回本机默认值 */
const { memory, save: saveMemory } = useProjectMemory(() => proj.root);

const agents = ref([]);
const paths = ref(null);
const pinfo = ref(null);
const tasks = ref([]);
const sessionCount = ref(0);
const askTimeout = ref(DEFAULT_ASK_TIMEOUT_SECS);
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
  try {
    agents.value = await invoke("list_agents");
    paths.value = await invoke("app_paths", { root: proj.root || null });
    if (!proj.root) {
      const v = Number(localStorage.getItem("coloop.askTimeout") || DEFAULT_ASK_TIMEOUT_SECS);
      if (v >= 10 && v <= 600) askTimeout.value = v;
    }
    await loadProject(proj.root);
  } catch (e) {
    showError(e);
  } finally {
    loading.value = false;
  }
}

async function saveTimeout() {
  const v = Math.min(600, Math.max(10, Number(askTimeout.value) || DEFAULT_ASK_TIMEOUT_SECS));
  askTimeout.value = v;
  if (proj.root) {
    await saveMemory({ ask_timeout_secs: v });
    showSnackbar(`已保存到项目记忆 · ${v} 秒`);
    return;
  }
  try {
    localStorage.setItem("coloop.askTimeout", String(v));
  } catch (_) {}
  showSnackbar(`已保存 · ${v} 秒（未选项目，仅本机默认）`);
}

async function initPolicy() {
  if (!proj.root) return;
  try {
    const p = await invoke("policy_init", { root: proj.root });
    showSnackbar(`已生成 ${p}`);
    pinfo.value = await invoke("policy_info", { root: proj.root });
  } catch (e) {
    showError(e);
  }
}

watch(() => proj.root, (r) => loadProject(r));
/* 项目记忆里的超时回来后填进输入框 */
watch(
  memory,
  (m) => {
    if (m?.ask_timeout_secs) askTimeout.value = m.ask_timeout_secs;
  },
  { immediate: true }
);
onMounted(load);
</script>

<template>
  <div class="page set-page">
    <M3LoadingOverlay :show="loading" label="正在加载设置…" />
    <M3PageHeader title="设置">
      <template #actions>
        <M3Button variant="tonal" icon="refresh" :loading="loading" @click="load">刷新</M3Button>
      </template>
    </M3PageHeader>

    <!-- 接入 -->
    <M3SectionLabel>
      接入
      <template #trailing>
        <span class="tiny">{{ doneCount }}/{{ steps.length }}</span>
      </template>
    </M3SectionLabel>
    <M3Card class="setup-panel">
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
        </div>
        <M3Button
          v-if="s.n === 4 && !s.done && proj.root"
          variant="tonal"
          size="sm"
          icon="description"
          @click="initPolicy"
        >生成模板</M3Button>
        <M3Button v-else-if="s.action" variant="text" size="sm" @click="go(s.tab)">
          {{ s.action }}
        </M3Button>
      </div>
    </M3Card>

    <!-- 行为 -->
    <M3SectionLabel>行为</M3SectionLabel>
    <M3Card class="set-panel">
      <div class="row wrap">
        <div class="grow">
          <b class="rowtitle">权限确认超时</b>
          <p class="desc">10–600 秒，超时拒绝；随项目记忆保存</p>
        </div>
        <input v-model.number="askTimeout" class="input num" type="number" min="10" max="600" aria-label="权限确认超时秒数" />
        <span class="tiny">秒</span>
        <M3Button variant="tonal" size="sm" icon="save" @click="saveTimeout">保存</M3Button>
      </div>
    </M3Card>

    <!-- Agent -->
    <M3SectionLabel>Agent</M3SectionLabel>
    <M3Card class="set-panel">
      <div v-for="a in agents" :key="a.id" class="agent">
        <div class="row wrap">
          <b class="rowtitle">{{ a.display }}</b>
          <M3Pill :tone="a.exists ? 'ok' : 'bad'">{{ a.exists ? "已安装" : "未安装" }}</M3Pill>
          <M3Pill v-if="a.model" tone="neutral" mono>{{ a.model }}</M3Pill>
        </div>
        <M3MetaList :items="[
          { k: '可执行', v: a.bin, mono: true },
          { k: '参数', v: a.args.join(' ') || '—', mono: true },
        ]" />
      </div>
    </M3Card>

    <!-- 存储 -->
    <M3SectionLabel>存储</M3SectionLabel>
    <M3Card v-if="paths" class="set-panel">
      <M3MetaList :items="[
        { k: '审计库', v: paths.audit_db, mono: true },
        { k: '自检记录', v: paths.checks_dir, mono: true },
        { k: '项目注册表', v: paths.projects_file, mono: true },
        { k: '隔离目录', v: paths.worktrees_dir || '选择项目后显示', mono: true },
        { k: '受管配置', v: paths.managed_dir, mono: true },
        { k: '探测工作区', v: paths.probe_dir, mono: true },
        { k: '自检工作区', v: paths.check_dir, mono: true },
      ]" />
    </M3Card>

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

.about {
  margin: 24px 4px 0;
}

.step-check {
  font-size: 15px;
}
</style>
