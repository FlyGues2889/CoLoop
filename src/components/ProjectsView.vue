<script setup>
import { ref, computed, watch, inject, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";

const proj = inject("project");
const go = inject("go", () => {});

const info = ref(null);
const tasks = ref([]);
const input = ref("");
const busy = ref(false);
const adding = ref(false);
const error = ref("");
const detail = ref(null); // 弹窗中展示的板块

/* 莫奈固定色：语言构成 + 经手 AI 标识 + 分组底色 */
const MONET = ["#5b8cad", "#6fa08e", "#c9a46a", "#9384bc", "#c68c82"];
const GROUP_TINTS = ["#5b8cad", "#6fa08e", "#9384bc", "#c9a46a", "#c68c82", "#4f8f9e", "#8f9e6b"];
const AGENTS = {
  opencode: { name: "OpenCode", color: "#5b8cad", letter: "O" },
  workbuddy: { name: "WorkBuddy Code", color: "#6fa08e", letter: "W" },
  dsh: { name: "DSH", color: "#9384bc", letter: "D" },
};

function agentOf(id) {
  return AGENTS[id] || { name: id || "未知", color: "#8a8f95", letter: (id || "?").slice(0, 1).toUpperCase() };
}

/* 哪些 AI 经手过哪些板块（任务书：任务归属板块 + 执行 Agent，草稿不算） */
const sectorAgents = computed(() => {
  const m = {};
  for (const t of tasks.value) {
    if (!t.sector || t.status === "draft" || !t.agent) continue;
    if (!m[t.sector]) m[t.sector] = [];
    if (!m[t.sector].some((x) => x.agent === t.agent)) m[t.sector].push({ agent: t.agent });
  }
  return m;
});

/* 包含关系树：项目 ⊃ 分组（如 src、crates）⊃ 板块；单板块目录直接是板块 */
const tree = computed(() => {
  if (!info.value) return [];
  const gmap = new Map();
  for (const s of info.value.sectors) {
    const dir = s.dir === "." ? "root" : s.dir;
    const parts = dir === "root" ? [] : dir.split("/");
    const key = parts.length > 1 ? parts[0] : dir;
    const gname = parts.length > 1 ? parts[0] : s.name;
    if (!gmap.has(key)) gmap.set(key, { key, name: gname, sectors: [] });
    gmap.get(key).sectors.push(s);
  }
  return [...gmap.values()].map((g, gi) => ({
    ...g,
    tint: GROUP_TINTS[gi % GROUP_TINTS.length],
    single: g.sectors.length === 1,
    kids: g.sectors.map((s) => ({
      s,
      label: s.name === g.name && g.sectors.length > 1 ? "直属" : s.name,
      agents: sectorAgents.value[s.id] || [],
    })),
  }));
});

const detailAgents = computed(() => (detail.value ? sectorAgents.value[detail.value.id] || [] : []));

function pct(l) {
  return Math.max(3, Math.round((l.share || 0) * 100)) + "%";
}

function color(i) {
  return MONET[i % MONET.length];
}

function secStyle(s) {
  const w = 104 + Math.min(72, Math.sqrt(s.files || 0) * 9);
  return { minWidth: Math.round(w) + "px" };
}

function size(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}

function ago(ts) {
  if (!ts) return "";
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - ts);
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  if (diff < 86400 * 30) return `${Math.floor(diff / 86400)} 天前`;
  return new Date(ts * 1000).toLocaleDateString("zh-CN");
}

async function scan() {
  const r = proj.root;
  if (!r || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    const res = await invoke("project_open", { root: r });
    info.value = res;
    tasks.value = await invoke("tasks_list", { root: r });
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function addFirst() {
  if (!input.value.trim() || adding.value) return;
  adding.value = true;
  error.value = "";
  try {
    await proj.add(input.value);
    input.value = "";
  } catch (e) {
    error.value = String(e);
  } finally {
    adding.value = false;
  }
}

function onKey(e) {
  if (e.key === "Escape") detail.value = null;
}

watch(
  () => proj.root,
  (r) => {
    info.value = null;
    tasks.value = [];
    detail.value = null;
    if (r) scan();
  },
  { immediate: true }
);

onMounted(() => window.addEventListener("keydown", onKey));
onUnmounted(() => window.removeEventListener("keydown", onKey));
</script>

<template>
  <div class="page map-page">
    <header class="page-head">
      <h1>地图</h1>
      <div v-if="proj.root" class="page-actions">
        <button class="btn btn-tonal" :disabled="busy" @click="scan">
          {{ busy ? "扫描中" : "重新扫描" }}
        </button>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <!-- 无项目 -->
    <section v-if="!proj.root" class="empty-card">
      <p class="empty-title">添加项目</p>
      <p class="empty-sub">选一个本地 Git 仓库</p>
      <form class="add-row" @submit.prevent="addFirst">
        <input
          v-model="input"
          class="input mono"
          placeholder="E:/path/to/repo"
          spellcheck="false"
          autocomplete="off"
        />
        <button class="btn btn-primary" type="submit" :disabled="!input.trim() || adding">
          {{ adding ? "打开中" : "添加项目" }}
        </button>
      </form>
    </section>

    <template v-else-if="info">
      <!-- 仓库 -->
      <section class="panel repo">
        <div class="repo-title">
          <span class="repo-name">{{ info.name }}</span>
          <span v-if="info.is_git" class="pill accent mono">{{ info.branch || "无分支" }}</span>
          <span v-if="info.dirty_total" class="pill warn">{{ info.dirty_total }} 处未提交</span>
          <span class="pill neutral">{{ info.total_files }} 文件 · {{ size(info.total_bytes) }}</span>
        </div>
        <div class="repo-path mono">{{ info.root }}</div>
        <div v-if="info.head_subject" class="repo-head">
          <span class="dot" aria-hidden="true"></span>
          <span class="head-subject">{{ info.head_subject }}</span>
          <span class="tiny">{{ info.head_author }} · {{ ago(info.head_time) }}</span>
        </div>
      </section>

      <p v-if="info.note" class="note">{{ info.note }}</p>

      <!-- 嵌套圆角矩形项目地图 -->
      <div class="group-label">
        <span>板块包含</span>
        <span class="legend">
          <span v-for="(a, k) in AGENTS" :key="k" class="ag">
            <i :style="{ background: a.color }">{{ a.letter }}</i>{{ a.name }}
          </span>
        </span>
      </div>

      <section class="atlas" :aria-label="`${info.name} 项目地图：项目包含分组，分组包含板块，点击板块查看详情`">
        <div class="atlas-title">
          <b>{{ info.name }}</b>
          <span class="tiny">{{ info.sectors.length }} 板块</span>
        </div>

        <div class="atlas-groups">
          <div
            v-for="g in tree"
            :key="g.key"
            class="grp"
            :class="{ single: g.single }"
            :style="{ background: g.single ? 'transparent' : g.tint + '1f' }"
          >
            <span v-if="!g.single" class="grp-name">{{ g.name }}</span>
            <div class="grp-kids">
              <button
                v-for="k in g.kids"
                :key="k.s.id"
                class="sec"
                :class="{
                  busy: k.s.tasks.length,
                  dirty: k.s.dirty.length && !k.s.tasks.length,
                }"
                :style="secStyle(k.s)"
                :aria-label="`${k.label} 板块，${k.s.files} 个文件`"
                @click="detail = k.s"
              >
                <span class="sec-top">
                  <span class="sec-name">{{ k.label }}</span>
                  <span v-if="k.s.tasks.length" class="sec-dot busy-dot" aria-hidden="true"></span>
                  <span v-else-if="k.s.dirty.length" class="sec-dot dirty-dot" aria-hidden="true"></span>
                </span>
                <span class="sec-meta">
                  {{ k.s.files }} 文件 · {{ size(k.s.bytes) }}
                </span>
                <span class="sec-bar" aria-hidden="true">
                  <span
                    v-for="(l, i) in k.s.langs"
                    :key="l.name"
                    :style="{ width: pct(l), background: color(i) }"
                  ></span>
                  <span v-if="!k.s.langs.length" class="sec-bar-empty"></span>
                </span>
                <span v-if="k.agents.length" class="sec-agents">
                  <i
                    v-for="a in k.agents.slice(0, 3)"
                    :key="a.agent"
                    :style="{ background: agentOf(a.agent).color }"
                    :title="agentOf(a.agent).name"
                  >{{ agentOf(a.agent).letter }}</i>
                  <span class="tiny">{{ k.agents.map((a) => agentOf(a.agent).name).join(" · ") }}</span>
                </span>
              </button>
            </div>
          </div>
        </div>
      </section>

      <!-- 分支 -->
      <template v-if="info.is_git && info.branches.length">
        <div class="group-label">
          <span>分支</span>
          <button class="link" @click="go('branches')">合并与预检</button>
        </div>
        <section class="panel branches">
          <button v-for="b in info.branches" :key="b.name" class="brow" @click="go('branches')">
            <span
              class="pill"
              :class="
                b.name === info.branch
                  ? 'accent'
                  : b.name.startsWith('task/')
                  ? 'ok'
                  : 'neutral'
              "
            >
              {{
                b.name === info.branch
                  ? "当前"
                  : b.name.startsWith("task/")
                  ? "任务"
                  : "分支"
              }}
            </span>
            <span class="mono bname">{{ b.name }}</span>
            <span v-if="b.ahead" class="tiny">领先 {{ b.ahead }}</span>
            <span v-if="b.changed" class="tiny">改 {{ b.changed }} 文件</span>
            <span class="bsub grow">{{ b.subject || "无提交" }}</span>
            <span class="tiny">{{ ago(b.time) }}</span>
          </button>
        </section>
      </template>
    </template>

    <section v-else class="empty-card">
      <p class="empty-title">正在扫描…</p>
    </section>

    <!-- 板块详情弹窗 -->
    <div v-if="detail" class="dlg-overlay" @click.self="detail = null">
      <div class="dlg" role="dialog" aria-modal="true" :aria-label="`${detail.name} 板块详情`">
        <header class="dlg-head">
          <div class="grow">
            <h3>{{ detail.name }}</h3>
            <span class="mono tiny">{{ detail.dir === "." ? "根目录" : detail.dir + "/" }}</span>
          </div>
          <span class="pill neutral">{{ detail.files }} 文件 · {{ size(detail.bytes) }}</span>
          <button class="icon-btn" aria-label="关闭" @click="detail = null">
            <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
              <path d="M4 4l8 8M12 4l-8 8" />
            </svg>
          </button>
        </header>

        <div class="dlg-body">
          <div class="kv">
            <span class="k">绑定路径</span>
            <span class="v">
              <code v-for="p in detail.paths" :key="p" class="path-chip">{{ p }}</code>
            </span>
          </div>

          <div v-if="detailAgents.length" class="kv">
            <span class="k">经手 AI</span>
            <span class="v agents-row">
              <span v-for="a in detailAgents" :key="a.agent" class="ag-chip">
                <i :style="{ background: agentOf(a.agent).color }">{{ agentOf(a.agent).letter }}</i>
                {{ agentOf(a.agent).name }}
              </span>
            </span>
          </div>

          <div v-if="detail.langs.length" class="kv">
            <span class="k">构成</span>
            <span class="v langs">
              <span v-for="(l, i) in detail.langs" :key="l.name" class="lang">
                <i :style="{ background: color(i) }"></i>
                {{ l.name }}
                <span class="muted">{{ Math.round(l.share * 100) }}%</span>
              </span>
            </span>
          </div>

          <div v-if="detail.dirty.length" class="kv">
            <span class="k">未提交</span>
            <ul class="files">
              <li v-for="f in detail.dirty" :key="f" class="mono">
                <span class="wdot" aria-hidden="true"></span>{{ f }}
              </li>
            </ul>
          </div>

          <div v-if="detail.tasks.length" class="kv">
            <span class="k">任务分支</span>
            <div class="tasks">
              <div v-for="t in detail.tasks" :key="t.branch" class="task">
                <div class="row">
                  <span class="mono branch">{{ t.branch }}</span>
                  <span class="pill accent">领先 {{ t.ahead }}</span>
                </div>
                <div class="task-sub">{{ t.subject }} · {{ ago(t.time) }}</div>
                <div v-for="f in t.files" :key="f" class="task-file mono">{{ f }}</div>
              </div>
            </div>
          </div>

          <p v-if="!detail.dirty.length && !detail.tasks.length && !detailAgents.length" class="quiet">
            无改动，无任务分支
          </p>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.map-page {
  max-width: 960px;
}

.add-row {
  display: flex;
  gap: 8px;
  max-width: 520px;
  margin: 18px auto 0;
}

.add-row .input {
  flex: 1;
  min-width: 0;
}

.repo {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 20px 22px;
}

.repo-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.repo-name {
  font-size: 24px;
  line-height: 32px;
  font-weight: 500;
  margin-right: 4px;
}

.repo-path {
  font-size: 12px;
  color: var(--on-surface-variant);
  word-break: break-all;
  user-select: text;
}

.repo-head {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  min-width: 0;
}

.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--primary);
  flex: none;
}

.head-subject {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.repo-head .tiny {
  flex: none;
}

.note {
  margin: 12px 0 0;
  padding: 12px 16px;
  border-radius: var(--r-lg);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 13px;
}

/* ---- 图例 ---- */
.legend {
  display: inline-flex;
  align-items: center;
  gap: 12px;
  font-size: 12px;
  font-weight: 500;
  color: var(--on-surface-variant);
}

.ag {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.legend .ag i,
.ag-chip i {
  width: 18px;
  height: 18px;
  border-radius: 50%;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #fff;
  font-size: 10px;
  font-weight: 700;
  font-style: normal;
  line-height: 1;
  flex: none;
}

/* ---- 嵌套圆角矩形地图：项目 ⊃ 分组 ⊃ 板块 ---- */
.atlas {
  background: var(--surface-container);
  border-radius: var(--r-2xl);
  padding: 18px 20px 20px;
}

.atlas-title {
  display: flex;
  align-items: baseline;
  gap: 8px;
  margin-bottom: 12px;
  padding: 0 4px;
}

.atlas-title b {
  font-size: 16px;
  line-height: 24px;
  font-weight: 600;
}

.atlas-groups {
  display: flex;
  flex-wrap: wrap;
  align-items: stretch;
  gap: 12px;
}

.grp {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border-radius: 22px;
  min-width: 0;
}

.grp.single {
  padding: 0;
  border-radius: var(--r-lg);
}

.grp-name {
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
  padding: 0 4px;
}

.grp-kids {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: stretch;
}

.sec {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 10px 12px 9px;
  border: none;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  color: var(--on-surface);
  text-align: left;
  transition: background var(--dur-effects) var(--ease-effects),
    box-shadow var(--dur-effects) var(--ease-effects),
    transform var(--dur-spatial-fast) var(--ease-spatial-fast);
}

.sec:hover {
  background: var(--surface-container-high);
}

.sec:active {
  transform: scale(0.98);
}

.sec.busy {
  box-shadow: inset 0 0 0 2px var(--tertiary);
}

.sec.dirty {
  box-shadow: inset 0 0 0 2px #c9a46a;
}

.sec-top {
  display: flex;
  align-items: center;
  gap: 6px;
}

.sec-name {
  font-size: 13.5px;
  line-height: 20px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sec-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  flex: none;
}

.busy-dot {
  background: var(--tertiary);
}

.dirty-dot {
  background: #c9a46a;
}

.sec-meta {
  font-size: 11.5px;
  line-height: 16px;
  color: var(--on-surface-variant);
  white-space: nowrap;
}

.sec-bar {
  display: flex;
  gap: 2px;
  height: 3px;
  border-radius: var(--r-full);
  overflow: hidden;
}

.sec-bar > span {
  display: block;
  height: 100%;
  flex: none;
  border-radius: var(--r-full);
}

.sec-bar-empty {
  flex: 1;
  background: var(--outline-variant);
  opacity: 0.5;
}

.sec-agents {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  margin-top: 1px;
}

.sec-agents i {
  width: 16px;
  height: 16px;
  border-radius: 50%;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #fff;
  font-size: 9px;
  font-weight: 700;
  font-style: normal;
  line-height: 1;
}

.sec-agents .tiny {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  margin-left: 2px;
}

/* ---- 板块详情弹窗 ---- */
.dlg-overlay {
  position: fixed;
  inset: 0;
  z-index: 40;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--scrim);
  padding: 24px;
}

.dlg {
  width: 520px;
  max-width: 100%;
  max-height: calc(100vh - 80px);
  display: flex;
  flex-direction: column;
  background: var(--surface-container-high);
  border-radius: var(--r-2xl);
  padding: 22px 22px 20px;
  box-shadow: 0 10px 34px rgba(0, 0, 0, 0.24);
  animation: dlg-in var(--dur-spatial-fast) var(--ease-spatial-fast) both;
}

@keyframes dlg-in {
  from {
    opacity: 0;
    transform: scale(0.94);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.dlg-head {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  margin-bottom: 14px;
}

.dlg-head h3 {
  margin: 0;
  font-size: 20px;
  line-height: 28px;
  font-weight: 600;
}

.icon-btn {
  width: 36px;
  height: 36px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: var(--on-surface-variant);
  transition: background var(--dur-effects) var(--ease-effects);
}

.icon-btn:hover {
  background: var(--surface-container-highest);
  color: var(--on-surface);
}

.dlg-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
  overflow-y: auto;
}

.kv {
  display: grid;
  grid-template-columns: 72px 1fr;
  gap: 10px;
  align-items: start;
}

.kv .k {
  font-size: 12px;
  line-height: 22px;
  color: var(--on-surface-variant);
}

.agents-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 12px;
  align-items: center;
}

.ag-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
}

.path-chip {
  display: inline-block;
  padding: 3px 10px;
  margin: 0 6px 4px 0;
  border-radius: var(--r-sm);
  background: var(--surface-container-lowest);
  font-family: var(--mono);
  font-size: 12px;
  user-select: text;
}

.langs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 14px;
  font-size: 13px;
}

.lang {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.lang i {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  display: inline-block;
}

.files {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.files li {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  border-radius: var(--r-sm);
  background: var(--surface-container-lowest);
  font-size: 12px;
  user-select: text;
}

.wdot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: #c9a46a;
  flex: none;
}

.tasks {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.task {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.branch {
  font-size: 13px;
  font-weight: 600;
  user-select: text;
}

.task-sub {
  font-size: 12px;
  color: var(--on-surface-variant);
}

.task-file {
  font-size: 12px;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.link {
  border: none;
  background: transparent;
  padding: 4px 10px;
  border-radius: var(--r-full);
  color: var(--primary);
  font-size: 12px;
  font-weight: 600;
}

.link:hover {
  background: var(--surface-container-high);
}

.branches {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 10px;
}

.brow {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border: none;
  border-radius: var(--r-lg);
  background: transparent;
  color: var(--on-surface);
  font-size: 13px;
  text-align: left;
  min-width: 0;
  transition: background var(--dur-effects) var(--ease-effects);
}

.brow:hover {
  background: var(--surface-container-high);
}

.bname {
  font-size: 13px;
  font-weight: 600;
  flex: none;
  max-width: 200px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.bsub {
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
