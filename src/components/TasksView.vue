<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const projects = ref([]);
const root = ref("");
const info = ref(null);
const tasks = ref([]);
const agents = ref([]);
const filter = ref("all");
const selectedId = ref(null);
const editing = ref(null);
const dispatching = ref(null);
const merging = ref(null);
const dresult = ref(null);
const flash = ref("");
const error = ref("");
const busy = ref(false);

const STATUS = {
  draft: { label: "草稿", cls: "neutral" },
  running: { label: "执行中", cls: "accent" },
  review: { label: "待审查", cls: "warn" },
  merged: { label: "已合并", cls: "ok" },
  terminated: { label: "已终止", cls: "neutral" },
  failed: { label: "失败", cls: "bad" },
};
const FILTERS = ["all", "draft", "running", "review", "merged", "terminated", "failed"];

function statusOf(s) {
  return STATUS[s] || { label: s || "未知", cls: "neutral" };
}

function agentName(id) {
  return agents.value.find((a) => a.id === id)?.display || id || "未指定";
}

function countOf(f) {
  return f === "all" ? tasks.value.length : tasks.value.filter((t) => t.status === f).length;
}

const visible = computed(() =>
  filter.value === "all" ? tasks.value : tasks.value.filter((t) => t.status === filter.value)
);

const sel = computed(() => tasks.value.find((t) => t.id === selectedId.value) || null);

const agentsOk = computed(() => agents.value.filter((a) => a.exists && a.ok === true));

const editingCanSave = computed(
  () =>
    editing.value &&
    editing.value.title.trim().length > 0 &&
    editing.value.goal.trim().length > 0 &&
    editing.value.agent
);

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

function stopLabel(s) {
  if (!s) return "结束";
  if (s.startsWith("EndTurn")) return "已完成";
  if (s.startsWith("Cancelled")) return "已取消";
  if (s.startsWith("MaxTokens")) return "超出 Token";
  return s;
}

async function loadProject(r) {
  error.value = "";
  busy.value = true;
  try {
    root.value = r;
    try {
      localStorage.setItem("coloop.lastProject", r);
    } catch (_) {}
    info.value = await invoke("project_open", { root: r });
    root.value = info.value.root;
    tasks.value = await invoke("tasks_list", { root: root.value });
    if (!tasks.value.some((t) => t.id === selectedId.value)) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function load() {
  try {
    agents.value = await invoke("list_agents");
    projects.value = await invoke("projects_list");
    if (!projects.value.length) {
      root.value = "";
      info.value = null;
      tasks.value = [];
      return;
    }
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) {}
    const pick =
      projects.value.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) ||
      projects.value[0];
    await loadProject(pick.root);
  } catch (e) {
    error.value = String(e);
  }
}

function startNew() {
  error.value = "";
  flash.value = "";
  dresult.value = null;
  editing.value = {
    id: "",
    title: "",
    goal: "",
    acceptanceText: "",
    agent: agentsOk.value[0]?.id || "",
    sector: "",
  };
}

function cancelEdit() {
  editing.value = null;
}

async function saveNew() {
  if (!editingCanSave.value) return;
  const e = editing.value;
  const task = {
    id: "",
    title: e.title.trim(),
    goal: e.goal.trim(),
    acceptance: e.acceptanceText
      .split("\n")
      .map((x) => x.trim())
      .filter(Boolean)
      .map((text) => ({ text, done: false })),
    agent: e.agent,
    sector: e.sector || null,
    status: "draft",
  };
  try {
    const list = await invoke("task_upsert", { root: root.value, task });
    tasks.value = list;
    editing.value = null;
    if (list.length) selectedId.value = list[0].id;
  } catch (err) {
    error.value = String(err);
  }
}

async function saveTask(t) {
  try {
    tasks.value = await invoke("task_upsert", { root: root.value, task: t });
  } catch (e) {
    error.value = String(e);
  }
}

function toggleAcceptance(t, idx) {
  const acceptance = t.acceptance.map((a, i) =>
    i === idx ? { ...a, done: !a.done } : a
  );
  saveTask({ ...t, acceptance });
}

async function removeTask(t) {
  if (!confirm(`删除任务「${t.title}」？`)) return;
  try {
    tasks.value = await invoke("task_delete", { root: root.value, id: t.id });
    if (selectedId.value === t.id) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
    dresult.value = null;
  } catch (e) {
    error.value = String(e);
  }
}

async function dispatch(t) {
  if (dispatching.value) return;
  error.value = "";
  flash.value = "";
  dresult.value = null;
  dispatching.value = t.id;
  selectedId.value = t.id;
  let askTimeout = 60;
  try {
    askTimeout = Number(localStorage.getItem("coloop.askTimeout") || 60) || 60;
  } catch (_) {}
  try {
    const res = await invoke("task_dispatch", {
      root: root.value,
      id: t.id,
      askTimeout,
    });
    dresult.value = res;
    tasks.value = await invoke("tasks_list", { root: root.value });
    try {
      info.value = await invoke("project_open", { root: root.value });
    } catch (_) {}
  } catch (e) {
    error.value = String(e);
  } finally {
    dispatching.value = null;
    try {
      tasks.value = await invoke("tasks_list", { root: root.value });
    } catch (_) {}
  }
}

async function mergeTask(t) {
  if (merging.value) return;
  error.value = "";
  flash.value = "";
  merging.value = t.id;
  try {
    const res = await invoke("task_merge", { root: root.value, id: t.id });
    flash.value = res.merge.message;
    tasks.value = await invoke("tasks_list", { root: root.value });
    info.value = await invoke("project_open", { root: root.value });
  } catch (e) {
    error.value = String(e);
  } finally {
    merging.value = null;
  }
}

onMounted(load);
</script>

<template>
  <div class="page tasks-page">
    <header class="page-head">
      <div>
        <h1>任务</h1>
        <p class="sub">任务书存在 .project-os/tasks.json；派发建任务分支与 worktree，完成后待审查、合并或重试</p>
      </div>
      <div class="page-head-actions">
        <button class="btn btn-tonal" :disabled="busy || !root" @click="loadProject(root)">
          {{ busy ? "刷新中…" : "刷新" }}
        </button>
        <button class="btn btn-primary" :disabled="!root || !!editing" @click="startNew">
          新建任务
        </button>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div v-if="!projects.length" class="empty-card">
      <p class="empty-title">还没有项目</p>
      <p class="empty-sub">任务书存在项目目录里。先到「项目」页接入一个本地仓库，再回来新建任务。</p>
      <button class="btn btn-primary" style="margin-top: 14px" @click="go('projects')">
        去接入项目
      </button>
    </div>

    <template v-else>
      <div class="chips" style="margin-bottom: 12px">
        <button
          v-for="p in projects"
          :key="p.root"
          class="chip-btn"
          :class="{ on: root && p.root === root }"
          :disabled="busy || !!dispatching"
          @click="loadProject(p.root)"
        >
          {{ p.name }}
        </button>
      </div>

      <!-- 新建任务 -->
      <section v-if="editing" class="panel form">
        <h3 class="panel-title">新建任务</h3>
        <div class="field">
          <label class="flabel" for="t-title">标题</label>
          <input id="t-title" v-model="editing.title" class="input" placeholder="一句话说明要完成的事" />
        </div>
        <div class="field">
          <label class="flabel" for="t-goal">任务说明（目标）</label>
          <textarea id="t-goal" v-model="editing.goal" class="input" rows="4" placeholder="描述目标、约束与不要做的事，越具体越好…"></textarea>
        </div>
        <div class="field">
          <label class="flabel" for="t-acc">验收标准（每行一条，可稍后在详情里逐条勾选）</label>
          <textarea id="t-acc" v-model="editing.acceptanceText" class="input" rows="3" placeholder="例如：&#10;新增页面可正常构建&#10;不修改其他板块文件"></textarea>
        </div>
        <div class="two">
          <div class="field">
            <span class="flabel">Agent（仅已通过安全自检的可选）</span>
            <div class="chips">
              <button
                v-for="a in agents"
                :key="a.id"
                class="chip-btn"
                :class="{ on: editing.agent === a.id }"
                :disabled="!(a.exists && a.ok === true)"
                :title="a.ok === true ? a.display : '未通过安全自检'"
                @click="editing.agent = a.id"
              >
                {{ a.display }}
              </button>
            </div>
          </div>
          <div class="field">
            <label class="flabel" for="t-sector">板块（沙箱收窄到该板块路径）</label>
            <select id="t-sector" v-model="editing.sector" class="input">
              <option value="">不限板块（工作区根）</option>
              <option v-for="s in info?.sectors || []" :key="s.id" :value="s.id">
                {{ s.name }} · {{ s.paths[0] }}
              </option>
            </select>
          </div>
        </div>
        <div class="row">
          <button class="btn btn-primary" :disabled="!editingCanSave" @click="saveNew">保存为草稿</button>
          <button class="btn btn-ghost" @click="cancelEdit">取消</button>
          <span v-if="!agentsOk.length" class="tiny">没有可用的 Agent：先到「Agent」页通过自检</span>
        </div>
      </section>

      <!-- 状态筛选 -->
      <div class="chips" style="margin-bottom: 12px">
        <button
          v-for="f in FILTERS"
          :key="f"
          class="chip-btn"
          :class="{ on: filter === f }"
          @click="filter = f"
        >
          {{ f === "all" ? "全部" : statusOf(f).label }}
          <span class="cnt">{{ countOf(f) }}</span>
        </button>
      </div>

      <div class="split">
        <!-- 列表 -->
        <div class="list">
          <p v-if="!visible.length" class="tiny" style="padding: 6px 4px">
            {{ tasks.length ? "该状态下没有任务" : "还没有任务：点右上角「新建任务」" }}
          </p>
          <button
            v-for="t in visible"
            :key="t.id"
            class="item-btn"
            :class="{ on: selectedId === t.id }"
            @click="selectedId = t.id; dresult = null; flash = ''"
          >
            <div class="row">
              <span class="ttl">{{ t.title }}</span>
              <span class="grow"></span>
              <span class="pill" :class="statusOf(t.status).cls">{{ statusOf(t.status).label }}</span>
            </div>
            <div class="tmeta">
              <span>{{ agentName(t.agent) }}</span>
              <span v-if="t.sector" class="mono">· {{ t.sector }}</span>
              <span v-if="t.acceptance.length" class="dim">
                · 验收 {{ t.acceptance.filter((a) => a.done).length }}/{{ t.acceptance.length }}
              </span>
              <span class="grow"></span>
              <span class="dim">{{ ago(t.updated_at) }}</span>
            </div>
          </button>
        </div>

        <!-- 详情 -->
        <div>
          <section v-if="sel" class="panel detail">
            <div class="detail-head">
              <div class="grow">
                <h3>{{ sel.title }}</h3>
                <span class="mono sid">{{ sel.id }}</span>
              </div>
              <span class="pill" :class="statusOf(sel.status).cls">{{ statusOf(sel.status).label }}</span>
            </div>

            <p class="goal">{{ sel.goal }}</p>

            <div v-if="sel.acceptance.length" class="acc">
              <div class="flabel" style="margin-bottom: 4px">验收标准</div>
              <button
                v-for="(a, i) in sel.acceptance"
                :key="i"
                class="acc-row"
                :class="{ done: a.done }"
                :disabled="!!dispatching"
                @click="toggleAcceptance(sel, i)"
              >
                <span class="box" :class="{ on: a.done }" aria-hidden="true">
                  <svg v-if="a.done" viewBox="0 0 12 12" width="10" height="10" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 6.2 5 8.6l4.5-5" /></svg>
                </span>
                <span class="atext">{{ a.text }}</span>
              </button>
            </div>

            <div class="meta-grid">
              <div><span class="mk">Agent</span><span class="mv">{{ agentName(sel.agent) }}</span></div>
              <div>
                <span class="mk">板块</span>
                <span class="mv mono">{{ sel.sector || "不限（工作区根）" }}</span>
              </div>
              <div v-if="sel.branch"><span class="mk">分支</span><span class="mv mono">{{ sel.branch }}</span></div>
              <div v-if="sel.worktree"><span class="mk">Worktree</span><span class="mv mono">{{ sel.worktree }}</span></div>
              <div v-if="sel.session_id"><span class="mk">Session</span><span class="mv mono">{{ sel.session_id }}</span></div>
              <div v-if="sel.note"><span class="mk">备注</span><span class="mv">{{ sel.note }}</span></div>
            </div>

            <div class="row" style="margin-top: 4px">
              <button
                class="btn btn-primary"
                :disabled="!!dispatching || sel.status === 'running' || !(agents.find((a) => a.id === sel.agent)?.ok === true)"
                @click="dispatch(sel)"
              >
                {{ dispatching === sel.id ? "执行中…" : sel.status === "draft" ? "派发" : "重新派发" }}
              </button>
              <button
                v-if="sel.status === 'review' && sel.branch"
                class="btn btn-tonal"
                :disabled="!!merging || !!dispatching"
                @click="mergeTask(sel)"
              >
                {{ merging === sel.id ? "合并中…" : "合并到主分支" }}
              </button>
              <span class="grow"></span>
              <button class="btn btn-ghost btn-sm" :disabled="!!dispatching" @click="removeTask(sel)">删除</button>
            </div>

            <p v-if="dispatching === sel.id" class="hint">
              <span class="dot pulse" aria-hidden="true"></span>
              等待 Agent 执行，遇到权限请求会弹出确认（{{ agents.find((a) => a.id === sel.agent)?.display }}）
            </p>
            <p v-if="!agents.find((a) => a.id === sel.agent)?.ok" class="tiny" style="margin: 0">
              派发前必须让该 Agent 通过安全自检。
            </p>
          </section>

          <div v-else class="empty-card">
            <p class="empty-title">还没有选中任务</p>
            <p class="empty-sub">新建一个任务书并保存为草稿，然后在详情里派发。</p>
          </div>

          <p v-if="flash" class="flash">{{ flash }}</p>

          <!-- 最近一次派发结果 -->
          <section v-if="dresult" class="panel result">
            <div class="result-head">
              <span class="pill" :class="dresult.outcome.stop_reason?.startsWith('EndTurn') ? 'ok' : dresult.outcome.error ? 'bad' : 'warn'">
                {{ stopLabel(dresult.outcome.stop_reason) }}
              </span>
              <span class="sid mono">{{ dresult.outcome.session_id }}</span>
              <span class="grow"></span>
              <span class="tiny">{{ dresult.outcome.perms?.length || 0 }} 次权限请求</span>
            </div>
            <p v-if="dresult.outcome.error" class="err" style="margin: 0">{{ dresult.outcome.error }}</p>
            <pre v-if="dresult.outcome.assistant_text" class="answer">{{ dresult.outcome.assistant_text }}</pre>
            <p v-else-if="!dresult.outcome.error" class="tiny" style="margin: 0">Agent 没有返回文字结果。</p>
            <div v-if="dresult.outcome.perms?.length" class="verdicts">
              <div v-for="(p, i) in dresult.outcome.perms" :key="i" class="verdict">
                <span class="pill" :class="p.decision === 'allow' ? 'ok' : 'bad'">
                  {{ p.decision === "allow" ? "已允许" : "已拒绝" }}
                </span>
                <span class="vtext">
                  {{ p.tool || p.kind }}
                  <span class="dim">{{ p.title || p.command || "" }}</span>
                </span>
                <span class="dim vdim">{{ p.reason }}</span>
              </div>
            </div>
            <button class="link-inline" @click="go('activity')">查看完整事件流 →</button>
          </section>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.tasks-page {
  max-width: 1020px;
}

.form {
  display: flex;
  flex-direction: column;
  gap: 14px;
  margin-bottom: 12px;
}

.two {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 14px;
}

@media (max-width: 780px) {
  .two {
    grid-template-columns: 1fr;
  }
}

.ttl {
  font-size: 13px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tmeta {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 11.5px;
  color: var(--text-2);
  min-width: 0;
}

.tmeta .mono {
  color: var(--text-3);
}

.dim {
  color: var(--text-3);
}

.detail {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.detail-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.detail-head h3 {
  margin: 0;
  font-size: 17px;
  font-weight: 650;
  letter-spacing: -0.01em;
  line-height: 1.3;
}

.sid {
  font-size: 11.5px;
  color: var(--text-3);
  user-select: text;
}

.goal {
  margin: 0;
  padding: 12px 14px;
  border-radius: 10px;
  background: var(--bg);
  font-size: 13px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}

.acc {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.acc-row {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 7px 10px;
  border: none;
  border-radius: 9px;
  background: var(--bg);
  color: var(--text);
  text-align: left;
  font-size: 12.5px;
}

.acc-row:hover:not(:disabled) {
  background: var(--surface-2);
}

.box {
  width: 15px;
  height: 15px;
  flex: none;
  border-radius: 5px;
  background: var(--surface-2);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #fff;
}

.box.on {
  background: var(--accent);
}

.acc-row.done .atext {
  color: var(--text-2);
  text-decoration: line-through;
}

.meta-grid {
  display: flex;
  flex-direction: column;
  gap: 5px;
  font-size: 12px;
}

.meta-grid > div {
  display: grid;
  grid-template-columns: 68px 1fr;
  gap: 10px;
  align-items: start;
}

.mk {
  color: var(--text-2);
}

.mv {
  color: var(--text);
  word-break: break-all;
  user-select: text;
}

.hint {
  display: flex;
  align-items: center;
  gap: 7px;
  margin: 0;
  font-size: 12px;
  color: var(--text-2);
}

.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--accent);
  flex: none;
}

.flash {
  margin: 10px 0 0;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--ok-soft);
  color: var(--ok);
  font-size: 12.5px;
}

.result {
  margin-top: 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.result-head {
  display: flex;
  align-items: center;
  gap: 10px;
}

.answer {
  margin: 0;
  padding: 12px 14px;
  border-radius: 10px;
  background: var(--bg);
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif;
  font-size: 13px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 280px;
  overflow-y: auto;
  user-select: text;
}

.verdicts {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.verdict {
  display: flex;
  align-items: center;
  gap: 9px;
  background: var(--bg);
  border-radius: 10px;
  padding: 7px 10px;
  font-size: 12px;
}

.vtext {
  flex: 1;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.vdim {
  flex: none;
  font-size: 11.5px;
}

.link-inline {
  align-self: flex-start;
  border: none;
  background: transparent;
  color: var(--accent-text);
  font-size: 12px;
  font-weight: 550;
  padding: 2px 0;
}
</style>
