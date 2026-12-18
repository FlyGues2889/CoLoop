<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const agents = ref([]);
const stats = ref({ allow: 0, deny: 0, total: 0 });
const pinfo = ref(null);
const root = ref("");
const error = ref("");
const loading = ref(false);
const inited = ref("");

const okCount = computed(() => agents.value.filter((a) => a.ok === true).length);

const layers = computed(() => {
  const s = stats.value;
  const ok = okCount.value;
  const total = agents.value.length || 3;
  return [
    {
      lv: "L0",
      title: "派发前探测",
      text: `三项自检（权限回调 · 防篡改 · 绕过）；${ok}/${total} 个 Agent 通过，未通过或从未自检的一律禁止派发。`,
      cls: ok > 0 ? "ok" : "warn",
      tag: ok > 0 ? "已生效" : "待自检",
    },
    {
      lv: "L1",
      title: "平台策略层",
      text: "OpenCode 经 OPENCODE_CONFIG_CONTENT 全局层注入全类别 ask（工作区文件覆盖无效）；WorkBuddy 走动态篡改探测 + 拒绝写 .codebuddy/**。",
      cls: "ok",
      tag: "已生效",
    },
    {
      lv: "L2",
      title: "裁决层",
      text: `Project OS 接管 session/request_permission，只用 allow_once；命中预授权规则自动裁决，未命中弹出确认、超时拒绝。累计裁决 ${s.total} 条：放行 ${s.allow} / 拒绝 ${s.deny}。`,
      cls: "ok",
      tag: "已生效",
    },
    {
      lv: "L3",
      title: "路径沙箱",
      text: "工作区根为界，工作区外一律拒绝；任务选定板块后沙箱自动收窄到该板块路径，敏感路径与危险命令黑名单在裁决层匹配。",
      cls: "ok",
      tag: "已生效",
    },
    {
      lv: "L4",
      title: "审计分层",
      text: "裁决记录落本地 SQLite 并写 .project-os/audit/<session>.json；全量事件流进 SQLite，可按 Session 回放。",
      cls: "ok",
      tag: "已生效",
    },
    {
      lv: "L5",
      title: "进程级隔离",
      text: "未启用：mxc 在本机对 Node / Git 子进程不兼容，已降级为「平台策略 + 自建裁决 + 审计」。ACP 门禁拦不住进程直接读写，界面如实声明。",
      cls: "warn",
      tag: "未启用",
    },
  ];
});

function agentState(a) {
  if (!a.exists) return { cls: "neutral", text: "未安装" };
  if (a.ok === true) return { cls: "ok", text: "可控" };
  if (a.ok === false) return { cls: "bad", text: "未通过" };
  return { cls: "neutral", text: "未自检" };
}

function actionCls(a) {
  if (a === "allow") return "ok";
  if (a === "deny") return "bad";
  return "warn";
}

function actionLabel(a) {
  if (a === "allow") return "放行";
  if (a === "deny") return "拒绝";
  return "询问";
}

async function load() {
  loading.value = true;
  error.value = "";
  try {
    const [ag, st] = await Promise.all([invoke("list_agents"), invoke("audit_stats")]);
    agents.value = ag;
    stats.value = st;
    const projects = await invoke("projects_list");
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) {}
    const pick =
      projects.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) || projects[0];
    if (pick) {
      root.value = pick.root;
      pinfo.value = await invoke("policy_info", { root: pick.root });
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
  <div class="page sec-page">
    <header class="page-head">
      <div>
        <h1>安全</h1>
        <p class="sub">六层防御的当前状态：哪些已生效、哪些没启用，都在这里如实写明</p>
      </div>
      <button class="btn btn-tonal" :disabled="loading" @click="load">
        {{ loading ? "刷新中…" : "刷新" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="group-label"><span>Agent 门禁</span></div>
    <section class="panel list-panel">
      <div v-for="a in agents" :key="a.id" class="kv-row">
        <span class="glyph" aria-hidden="true">{{ a.display.slice(0, 1) }}</span>
        <span class="aname">{{ a.display }}</span>
        <span class="grow"></span>
        <span class="tiny">{{ a.checked_at ? "自检于 " + a.checked_at.slice(0, 16).replace("T", " ") : "未自检" }}</span>
        <span class="pill" :class="agentState(a).cls">{{ agentState(a).text }}</span>
        <button class="btn btn-ghost btn-sm" @click="go('agents')">去自检</button>
      </div>
    </section>

    <div class="group-label"><span>六层防线</span></div>
    <section class="panel list-panel">
      <div v-for="l in layers" :key="l.lv" class="layer">
        <span class="lv" :class="l.cls">{{ l.lv }}</span>
        <div class="grow">
          <div class="lhead">
            <b class="ltitle">{{ l.title }}</b>
            <span class="pill" :class="l.cls">{{ l.tag }}</span>
          </div>
          <p class="ltext">{{ l.text }}</p>
        </div>
      </div>
    </section>

    <div class="group-label"><span>当前项目策略</span></div>
    <section v-if="pinfo" class="panel pol">
      <div class="row" style="flex-wrap: wrap">
        <span class="pill" :class="pinfo.source === 'project' ? 'ok' : 'neutral'">
          {{ pinfo.source === "project" ? "项目策略文件" : "内置默认策略" }}
        </span>
        <span class="mono ppath grow">{{ pinfo.path }}</span>
        <button v-if="!pinfo.exists" class="btn btn-tonal btn-sm" @click="initPolicy">
          生成 .project-os/policy.json 模板
        </button>
      </div>
      <p v-if="inited" class="flash">{{ inited }}</p>
      <p class="tiny" style="margin: 0">
        默认动作：{{ actionLabel(pinfo.policy.default) }}（命中规则先匹配，先写先得）
      </p>
      <div class="rules">
        <div v-for="(r, i) in pinfo.policy.rules" :key="i" class="rule">
          <span class="pill" :class="actionCls(r.action)">{{ actionLabel(r.action) }}</span>
          <span class="rtool mono">{{ r.tool || "*" }}</span>
          <span class="rtarget mono">{{ r.path || "" }}<template v-if="r.path && r.command"> · </template>{{ r.command || "" }}<template v-if="!r.path && !r.command">任意</template></span>
          <span class="tiny">#{{ i }}</span>
        </div>
      </div>
    </section>
    <p v-else class="quiet">还没有接入项目；接入后这里会显示该项目的预授权规则。</p>
  </div>
</template>

<style scoped>
.sec-page {
  max-width: 920px;
}

.group-label {
  display: flex;
  align-items: center;
  margin: 22px 2px 9px;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-2);
}

.list-panel {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 10px;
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

.layer {
  display: flex;
  gap: 12px;
  padding: 11px 10px;
  border-radius: 11px;
}

.layer:hover {
  background: var(--surface-2);
}

.lv {
  width: 30px;
  height: 24px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 7px;
  background: var(--ok-soft);
  color: var(--ok);
  font-size: 11.5px;
  font-weight: 700;
  margin-top: 1px;
}

.lv.warn {
  background: var(--warn-soft);
  color: var(--warn);
}

.lhead {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 3px;
}

.ltitle {
  font-size: 13px;
  font-weight: 650;
}

.ltext {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.6;
  color: var(--text-2);
}

.pol {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.ppath {
  font-size: 11.5px;
  color: var(--text-2);
  word-break: break-all;
  user-select: text;
}

.flash {
  margin: 0;
  padding: 8px 10px;
  border-radius: 9px;
  background: var(--ok-soft);
  color: var(--ok);
  font-size: 12px;
}

.rules {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.rule {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 6px 10px;
  border-radius: 9px;
  background: var(--bg);
  font-size: 12px;
  min-width: 0;
}

.rtool {
  flex: none;
  font-weight: 600;
  min-width: 62px;
}

.rtarget {
  flex: 1;
  min-width: 0;
  color: var(--text-2);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.quiet {
  margin: 0;
  font-size: 12.5px;
  color: var(--text-2);
}
</style>
