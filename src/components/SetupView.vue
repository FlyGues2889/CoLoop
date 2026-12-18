<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const agents = ref([]);
const projects = ref([]);
const root = ref("");
const pinfo = ref(null);
const tasks = ref([]);
const sessionCount = ref(0);
const loading = ref(false);
const error = ref("");
const inited = ref("");

const installed = computed(() => agents.value.filter((a) => a.exists));
const okAgents = computed(() => agents.value.filter((a) => a.ok === true));

const steps = computed(() => [
  {
    n: 1,
    title: "扫描本机 Agent",
    desc: installed.value.length
      ? `已发现 ${installed.value.length} / ${agents.value.length} 个：${installed.value.map((a) => a.display).join("、")}`
      : "还没有发现已安装的 Agent。需要至少安装一个支持 ACP 的 Agent（OpenCode / WorkBuddy Code / DSH）。",
    done: installed.value.length > 0,
    action: "去 Agent 页",
    tab: "agents",
  },
  {
    n: 2,
    title: "安全自检",
    desc: okAgents.value.length
      ? `${okAgents.value.length} 个 Agent 通过三项探测：权限回调、防篡改、Code Mode 绕过`
      : "对每个 Agent 跑三项探测。自检不通过的 Agent 一律禁止派发——这是区分「可控」与「裸奔」的唯一依据。",
    done: okAgents.value.length > 0,
    action: "去运行自检",
    tab: "agents",
  },
  {
    n: 3,
    title: "项目接入",
    desc: projects.value.length
      ? `已接入 ${projects.value.length} 个项目：${projects.value.map((p) => p.name).join("、")}`
      : "指定一个本地仓库路径，CoLoop 扫描目录生成板块地图，并把未提交改动和任务分支标到对应板块。",
    done: projects.value.length > 0,
    action: "去接入项目",
    tab: "projects",
  },
  {
    n: 4,
    title: "安全策略就位",
    desc: pinfo.value?.exists
      ? "项目已有 .project-os/policy.json，裁决按该策略文件执行"
      : "正在使用内置默认策略（工作区外拒绝、.project-os 禁止改写、危险命令拦截）。生成项目策略文件后可按项目定制并随 Git 版本化。",
    done: !!pinfo.value?.exists,
    action: pinfo.value?.exists ? "查看策略" : "",
    tab: "security",
  },
  {
    n: 5,
    title: "跑通第一个任务",
    desc:
      tasks.value.some((t) => t.status !== "draft") || sessionCount.value > 0
        ? "已有任务执行记录，可以去「活动」页回放事件流与权限裁决"
        : "在「任务」页新建任务书并派发：自动建任务分支与独立 worktree，完成后待审查。",
    done: tasks.value.some((t) => t.status !== "draft") || sessionCount.value > 0,
    action: "去任务页",
    tab: "tasks",
  },
]);

const doneCount = computed(() => steps.value.filter((s) => s.done).length);

async function load() {
  loading.value = true;
  error.value = "";
  inited.value = "";
  try {
    agents.value = await invoke("list_agents");
    projects.value = await invoke("projects_list");
    const sessions = await invoke("audit_sessions", { limit: 1 });
    sessionCount.value = sessions.length;
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) {}
    const pick =
      projects.value.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) ||
      projects.value[0];
    if (pick) {
      root.value = pick.root;
      pinfo.value = await invoke("policy_info", { root: pick.root });
      tasks.value = await invoke("tasks_list", { root: pick.root });
    } else {
      pinfo.value = null;
      tasks.value = [];
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function initPolicy() {
  if (!root.value) return;
  error.value = "";
  try {
    const p = await invoke("policy_init", { root: root.value });
    inited.value = `已生成 ${p}`;
    pinfo.value = await invoke("policy_info", { root: root.value });
  } catch (e) {
    error.value = String(e);
  }
}

onMounted(load);
</script>

<template>
  <div class="page setup-page">
    <header class="page-head">
      <div>
        <h1>引导</h1>
        <p class="sub">首次配置的每一步都自动检测：完成了就自动打勾，没完成给可执行的下一步</p>
      </div>
      <button class="btn btn-tonal" :disabled="loading" @click="load">
        {{ loading ? "检测中…" : "重新检测" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <section class="panel progress">
      <div class="row">
        <b>配置进度</b>
        <span class="grow"></span>
        <span class="tiny">{{ doneCount }} / {{ steps.length }} 步完成</span>
      </div>
      <div class="track" role="progressbar" :aria-valuenow="doneCount" aria-valuemin="0" :aria-valuemax="steps.length">
        <span class="fill" :style="{ width: (doneCount / steps.length) * 100 + '%' }"></span>
      </div>
    </section>

    <div class="steps">
      <section v-for="s in steps" :key="s.n" class="panel step" :class="{ done: s.done }">
        <span class="no" :class="{ done: s.done }" aria-hidden="true">
          <svg v-if="s.done" viewBox="0 0 12 12" width="11" height="11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 6.2 5 8.6l4.5-5" /></svg>
          <template v-else>{{ s.n }}</template>
        </span>
        <div class="grow">
          <div class="shead">
            <b class="stitle">{{ s.title }}</b>
            <span class="pill" :class="s.done ? 'ok' : 'neutral'">{{ s.done ? "已完成" : "待完成" }}</span>
          </div>
          <p class="sdesc">{{ s.desc }}</p>
          <p v-if="inited && s.n === 4" class="hint-ok">{{ inited }}</p>
        </div>
        <div class="acts">
          <button
            v-if="s.n === 4 && !s.done && root"
            class="btn btn-tonal btn-sm"
            @click="initPolicy"
          >
            生成策略模板
          </button>
          <button v-if="s.action" class="btn btn-ghost btn-sm" @click="go(s.tab)">
            {{ s.action }} →
          </button>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.setup-page {
  max-width: 880px;
}

.progress {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px 20px;
}

.track {
  height: 6px;
  border-radius: 3px;
  background: var(--surface-2);
  overflow: hidden;
}

.fill {
  display: block;
  height: 100%;
  border-radius: 3px;
  background: var(--accent);
  transition: width 0.25s ease;
}

.steps {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 12px;
}

.step {
  display: flex;
  align-items: flex-start;
  gap: 14px;
  padding: 16px 18px;
}

.no {
  width: 26px;
  height: 26px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 50%;
  background: var(--surface-2);
  color: var(--text-2);
  font-size: 12px;
  font-weight: 650;
  margin-top: 1px;
}

.no.done {
  background: var(--accent);
  color: #fff;
}

.shead {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 3px;
}

.stitle {
  font-size: 14px;
  font-weight: 650;
}

.sdesc {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.6;
  color: var(--text-2);
  word-break: break-word;
}

.hint-ok {
  margin: 6px 0 0;
  padding: 6px 9px;
  border-radius: 8px;
  background: var(--ok-soft);
  color: var(--ok);
  font-size: 11.5px;
  word-break: break-all;
}

.acts {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 4px;
  flex: none;
}
</style>
