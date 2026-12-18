<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import ActivityView from "./ActivityView.vue";

const proj = inject("project");
const go = inject("go", () => {});

const mode = ref("tasks");
const agents = ref([]);
const info = ref(null);
const tasks = ref([]);
const filter = ref("all");
const selectedId = ref(null);
const editing = ref(null);
const dispatching = ref(null);
const merging = ref(null);
const dresult = ref(null);
const flash = ref("");
const error = ref("");
const busy = ref(false);
const agentModels = ref({});
const modelLoading = ref({});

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
  return agents.value.find((a) => a.id === id)?.display || id || "—";
}

function countOf(f) {
  return f === "all" ? tasks.value.length : tasks.value.filter((t) => t.status === f).length;
}

const visible = computed(() =>
  filter.value === "all" ? tasks.value : tasks.value.filter((t) => t.status === filter.value)
);

const sel = computed(() => tasks.value.find((t) => t.id === selectedId.value) || null);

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
  if (!r) {
    info.value = null;
    tasks.value = [];
    return;
  }
  error.value = "";
  busy.value = true;
  try {
    info.value = await invoke("project_open", { root: r });
    tasks.value = await invoke("tasks_list", { root: r });
    if (!tasks.value.some((t) => t.id === selectedId.value)) {
      selectedId.value = tasks.value.length ? tasks.value[0].id : null;
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function loadAgents() {
  try {
    agents.value = await invoke("list_agents");
  } catch (e) {
    error.value = String(e);
  }
}

async function ensureModels(id) {
  if (!id || agentModels.value[id] || modelLoading.value[id]) return;
  modelLoading.value = { ...modelLoading.value, [id]: true };
  try {
    const m = await invoke("agent_models", { agent: id, refresh: false });
    agentModels.value = { ...agentModels.value, [id]: m };
  } catch (e) {
    agentModels.value = {
      ...agentModels.value,
      [id]: { ok: false, options: [], note: String(e) },
    };
  } finally {
    modelLoading.value = { ...modelLoading.value, [id]: false };
  }
}

function modelOptions(id) {
  return agentModels.value[id]?.options || [];
}

function defaultHint(id) {
  const a = agents.value.find((x) => x.id === id);
  return a?.model ? `（${a.model}）` : "";
}

function pickAgent(a) {
  if (!(a.exists && a.ok === true)) return;
  editing.value.agent = a.id;
  editing.value.model = "";
  ensureModels(a.id);
}

function setTaskModel(t, value) {
  saveTask({ ...t, model: value || null });
}

function startNew() {
  error.value = "";
  flash.value = "";
  dresult.value = null;
  editing.value = {
    title: "",
    goal: "",
    acceptanceText: "",
    agent: agents.value.find((a) => a.exists && a.ok === true)?.id || "",
    model: "",
    sector: "",
  };
  ensureModels(editing.value.agent);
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
    model: e.model || null,
    sector: e.sector || null,
    status: "draft",
  };
  try {
    const list = await invoke("task_upsert", { root: proj.root, task });
    tasks.value = list;
    editing.value = null;
    if (list.length) selectedId.value = list[0].id;
  } catch (err) {
    error.value = String(err);
  }
}

async function saveTask(t) {
  try {
    tasks.value = await invoke("task_upsert", { root: proj.root, task: t });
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
    tasks.value = await invoke("task_delete", { root: proj.root, id: t.id });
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
    const res = await invoke("task_dispatch", { root: proj.root, id: t.id, askTimeout });
    dresult.value = res;
    tasks.value = await invoke("tasks_list", { root: proj.root });
    try {
      info.value = await invoke("project_open", { root: proj.root });
    } catch (_) {}
  } catch (e) {
    error.value = String(e);
  } finally {
    dispatching.value = null;
    try {
      tasks.value = await invoke("tasks_list", { root: proj.root });
    } catch (_) {}
  }
}

async function mergeTask(t) {
  if (merging.value) return;
  error.value = "";
  flash.value = "";
  merging.value = t.id;
  try {
    const res = await invoke("task_merge", { root: proj.root, id: t.id });
    flash.value = res.merge.message;
    tasks.value = await invoke("tasks_list", { root: proj.root });
    info.value = await invoke("project_open", { root: proj.root });
  } catch (e) {
    error.value = String(e);
  } finally {
    merging.value = null;
  }
}

watch(
  () => proj.root,
  (r) => {
    dresult.value = null;
    flash.value = "";
    loadProject(r);
  },
  { immediate: true }
);
watch(
  () => sel.value?.agent,
  (id) => {
    if (id) ensureModels(id);
  }
);
onMounted(loadAgents);
</script>

<template>
  <div class="page tasks-page">
    <header class="page-head">
      <h1>任务</h1>
      <div class="page-actions">
        <div class="seg" role="tablist" aria-label="任务视图">
          <button class="seg-btn" :class="{ on: mode === 'tasks' }" role="tab" :aria-selected="mode === 'tasks'" @click="mode = 'tasks'">任务</button>
          <button class="seg-btn" :class="{ on: mode === 'activity' }" role="tab" :aria-selected="mode === 'activity'" @click="mode = 'activity'">活动</button>
        </div>
        <template v-if="mode === 'tasks'">
          <button class="btn btn-tonal" :disabled="busy || !proj.root" @click="loadProject(proj.root)">
            {{ busy ? "刷新中" : "刷新" }}
          </button>
          <button class="btn btn-primary" :disabled="!proj.root || !!editing" @click="startNew">
            新建任务
          </button>
        </template>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <ActivityView v-if="mode === 'activity'" embedded />

    <template v-else>
      <div v-if="!proj.root" class="empty-card">
        <p class="empty-title">还没有项目</p>
        <p class="empty-sub">从左上角选择或添加项目</p>
        <div class="empty-actions">
          <button class="btn btn-primary" @click="go('map')">去地图</button>
        </div>
      </div>

      <template v-else>
        <!-- 新建任务 -->
        <section v-if="editing" class="panel form">
          <h3 class="panel-title">新建任务</h3>
          <div class="field">
            <label class="flabel" for="t-title">标题</label>
            <input id="t-title" v-model="editing.title" class="input" placeholder="要完成什么" />
          </div>
          <div class="field">
            <label class="flabel" for="t-goal">任务说明</label>
            <textarea id="t-goal" v-model="editing.goal" class="input" rows="4" placeholder="目标与约束"></textarea>
          </div>
          <div class="field">
            <label class="flabel" for="t-acc">验收标准 · 每行一条</label>
            <textarea id="t-acc" v-model="editing.acceptanceText" class="input" rows="3" placeholder="完成后逐条勾选"></textarea>
          </div>
          <div class="two">
            <div class="field">
              <span class="flabel">Agent</span>
              <div class="chips">
                <button
                  v-for="a in agents"
                  :key="a.id"
                  class="chip-btn"
                  :class="{ on: editing.agent === a.id }"
                  :disabled="!(a.exists && a.ok === true)"
                  :title="a.ok === true ? '' : '未通过自检'"
                  @click="pickAgent(a)"
                >
                  {{ a.display }}
                </button>
              </div>
            </div>
            <div class="field">
              <label class="flabel" for="t-sector">板块</label>
              <select id="t-sector" v-model="editing.sector" class="input">
                <option value="">不限</option>
                <option v-for="s in info?.sectors || []" :key="s.id" :value="s.id">
                  {{ s.name }} · {{ s.paths[0] }}
                </option>
              </select>
            </div>
          </div>
          <div class="field">
            <label class="flabel" for="t-model">模型</label>
            <select id="t-model" v-model="editing.model" class="input">
              <option value="">平台默认{{ defaultHint(editing.agent) }}</option>
              <option v-for="o in modelOptions(editing.agent)" :key="o.value" :value="o.value">
                {{ o.label || o.value }}
              </option>
            </select>
            <span v-if="!modelOptions(editing.agent).length" class="tiny">未读到候选模型，将沿用平台当前模型</span>
          </div>
          <div class="row">
            <button class="btn btn-primary" :disabled="!editingCanSave" @click="saveNew">保存草稿</button>
            <button class="btn btn-ghost" @click="cancelEdit">取消</button>
          </div>
        </section>

        <!-- 状态筛选 -->
        <div class="chips filter-row">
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
            <p v-if="!visible.length" class="quiet list-empty">
              {{ tasks.length ? "没有该状态的任务" : "还没有任务" }}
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
                <span v-if="t.acceptance.length">· 验收 {{ t.acceptance.filter((a) => a.done).length }}/{{ t.acceptance.length }}</span>
                <span class="grow"></span>
                <span>{{ ago(t.updated_at) }}</span>
              </div>
            </button>
          </div>

          <!-- 详情 -->
          <div>
            <section v-if="sel" class="panel detail">
              <div class="detail-head">
                <div class="grow">
                  <h3>{{ sel.title }}</h3>
                  <span class="mono tiny">{{ sel.id }}</span>
                </div>
                <span class="pill" :class="statusOf(sel.status).cls">{{ statusOf(sel.status).label }}</span>
              </div>

              <p class="goal">{{ sel.goal }}</p>

              <div v-if="sel.acceptance.length" class="acc">
                <div class="flabel">验收标准</div>
                <button
                  v-for="(a, i) in sel.acceptance"
                  :key="i"
                  class="acc-row"
                  :class="{ done: a.done }"
                  :disabled="!!dispatching"
                  @click="toggleAcceptance(sel, i)"
                >
                  <span class="box" :class="{ on: a.done }" aria-hidden="true">
                    <span v-if="a.done" class="msr-fill acc-check" aria-hidden="true">check</span>
                  </span>
                  <span class="atext">{{ a.text }}</span>
                </button>
              </div>

              <div class="field model-field">
                <label class="flabel" for="d-model">模型</label>
                <select
                  id="d-model"
                  class="input"
                  :value="sel.model || ''"
                  :disabled="!!dispatching || sel.status === 'running' || sel.status === 'merged'"
                  @change="setTaskModel(sel, $event.target.value)"
                >
                  <option value="">平台默认</option>
                  <option v-for="o in modelOptions(sel.agent)" :key="o.value" :value="o.value">
                    {{ o.label || o.value }}
                  </option>
                </select>
              </div>

              <div class="meta-grid">
                <div><span class="mk">Agent</span><span class="mv">{{ agentName(sel.agent) }}</span></div>
                <div v-if="sel.model"><span class="mk">模型</span><span class="mv mono">{{ sel.model }}</span></div>
                <div><span class="mk">板块</span><span class="mv mono">{{ sel.sector || "不限" }}</span></div>
                <div v-if="sel.branch"><span class="mk">分支</span><span class="mv mono">{{ sel.branch }}</span></div>
                <div v-if="sel.worktree"><span class="mk">Worktree</span><span class="mv mono">{{ sel.worktree }}</span></div>
                <div v-if="sel.session_id"><span class="mk">Session</span><span class="mv mono">{{ sel.session_id }}</span></div>
                <div v-if="sel.note"><span class="mk">备注</span><span class="mv">{{ sel.note }}</span></div>
              </div>

              <div class="row">
                <button
                  class="btn btn-primary"
                  :disabled="!!dispatching || sel.status === 'running' || !(agents.find((a) => a.id === sel.agent)?.ok === true)"
                  :title="agents.find((a) => a.id === sel.agent)?.ok === true ? '' : '先让该 Agent 通过自检'"
                  @click="dispatch(sel)"
                >
                  {{ dispatching === sel.id ? "执行中" : sel.status === "draft" ? "派发" : "重新派发" }}
                </button>
                <button
                  v-if="sel.status === 'review' && sel.branch"
                  class="btn btn-tonal"
                  :disabled="!!merging || !!dispatching"
                  @click="mergeTask(sel)"
                >
                  {{ merging === sel.id ? "合并中" : "合并到主分支" }}
                </button>
                <span class="grow"></span>
                <button class="btn btn-ghost btn-sm" :disabled="!!dispatching" @click="removeTask(sel)">删除</button>
              </div>

              <p v-if="dispatching === sel.id" class="hint">
                <span class="dot pulse" aria-hidden="true"></span>
                等待权限确认 · {{ agentName(sel.agent) }}
              </p>
            </section>

            <div v-else class="empty-card">
              <p class="empty-title">还没有任务</p>
              <p class="empty-sub">点右上角「新建任务」</p>
            </div>

            <p v-if="flash" class="flash" style="margin-top: 12px">{{ flash }}</p>

            <!-- 最近一次派发结果 -->
            <section v-if="dresult" class="panel result">
              <div class="row">
                <span class="pill" :class="dresult.outcome.stop_reason?.startsWith('EndTurn') ? 'ok' : dresult.outcome.error ? 'bad' : 'warn'">
                  {{ stopLabel(dresult.outcome.stop_reason) }}
                </span>
                <span class="mono tiny sid">{{ dresult.outcome.session_id }}</span>
                <span class="grow"></span>
                <span class="tiny">{{ dresult.outcome.perms?.length || 0 }} 次权限请求</span>
              </div>
              <p v-if="dresult.outcome.error" class="err" style="margin: 0">{{ dresult.outcome.error }}</p>
              <pre v-if="dresult.outcome.assistant_text" class="answer">{{ dresult.outcome.assistant_text }}</pre>
              <p v-else-if="!dresult.outcome.error" class="quiet">无文字回复</p>
              <div v-if="dresult.outcome.perms?.length" class="verdicts">
                <div v-for="(p, i) in dresult.outcome.perms" :key="i" class="verdict">
                  <span class="pill" :class="p.decision === 'allow' ? 'ok' : 'bad'">
                    {{ p.decision === "allow" ? "已允许" : "已拒绝" }}
                  </span>
                  <span class="vtext">
                    {{ p.tool || p.kind }}
                    <span class="muted">{{ p.title || p.command || "" }}</span>
                  </span>
                  <span class="tiny vreason">{{ p.reason }}</span>
                </div>
              </div>
              <button class="link-inline" @click="mode = 'activity'">事件流</button>
            </section>
          </div>
        </div>
      </template>
    </template>
  </div>
</template>

<style scoped>
.tasks-page {
  max-width: 1020px;
}

/* M3 segmented button：任务 | 活动 */
.seg {
  display: inline-flex;
  height: 36px;
  padding: 2px;
  border-radius: var(--r-full);
  background: var(--surface-container);
}

.seg-btn {
  height: 32px;
  padding: 0 16px;
  border: none;
  border-radius: var(--r-full);
  background: transparent;
  color: var(--on-surface-variant);
  font-size: 13px;
  font-weight: 500;
  transition: background var(--dur-effects) var(--ease-effects),
    color var(--dur-effects) var(--ease-effects);
}

.seg-btn:hover:not(.on) {
  color: var(--on-surface);
}

.seg-btn.on {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-weight: 600;
}

.form {
  display: flex;
  flex-direction: column;
  gap: 14px;
  margin-bottom: 14px;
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

.filter-row {
  margin-bottom: 12px;
}

.list-empty {
  padding: 6px 4px;
}

.ttl {
  font-size: 14px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tmeta {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  color: var(--on-surface-variant);
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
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
  font-size: 18px;
  line-height: 26px;
  font-weight: 600;
}

.goal {
  margin: 0;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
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
  gap: 10px;
  min-height: 36px;
  padding: 6px 12px;
  border: none;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  color: var(--on-surface);
  text-align: left;
  font-size: 13px;
  transition: background var(--dur-effects) var(--ease-effects);
}

.acc-row:hover:not(:disabled) {
  background: var(--surface-container-high);
}

.box {
  width: 18px;
  height: 18px;
  flex: none;
  border-radius: var(--r-xs);
  background: var(--outline-variant);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--on-primary);
}

.box.on {
  background: var(--primary);
}

.acc-row.done .atext {
  color: var(--on-surface-variant);
  text-decoration: line-through;
}

.meta-grid {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12.5px;
}

.meta-grid > div {
  display: grid;
  grid-template-columns: 68px 1fr;
  gap: 10px;
  align-items: start;
}

.mk {
  color: var(--on-surface-variant);
}

.mv {
  word-break: break-all;
  user-select: text;
}

.hint {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  font-size: 13px;
  color: var(--on-surface-variant);
}

.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--primary);
  flex: none;
}

.result {
  margin-top: 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sid {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.answer {
  margin: 0;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  font-family: inherit;
  font-size: 13px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 260px;
  overflow-y: auto;
  user-select: text;
}

.verdicts {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.verdict {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  font-size: 12px;
}

.vtext {
  flex: 1;
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.vreason {
  flex: none;
}

.link-inline {
  align-self: flex-start;
  border: none;
  background: transparent;
  color: var(--primary);
  font-size: 13px;
  font-weight: 600;
  padding: 4px 0;
}

.acc-check {
  font-size: 14px;
}

.model-field {
  margin: 12px 0;
}
</style>
