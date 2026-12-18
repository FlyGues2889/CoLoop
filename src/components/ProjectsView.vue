<script setup>
import { ref, computed, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";

const projects = ref([]);
const info = ref(null);
const input = ref("");
const showAdd = ref(false);
const busy = ref(false);
const error = ref("");
const selectedId = ref(null);

const LAST_KEY = "coloop.lastProject";
const PALETTE = ["#0a84ff", "#30b0c7", "#ff9f0a", "#bf5af2", "#30d158"];

const sel = computed(
  () => info.value?.sectors.find((s) => s.id === selectedId.value) || null
);

function color(i) {
  return PALETTE[i % PALETTE.length];
}

function pct(l) {
  return Math.max(3, Math.round((l.share || 0) * 100)) + "%";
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

function samePath(a, b) {
  return (a || "").toLowerCase() === (b || "").toLowerCase();
}

async function openPath(root) {
  const r = (root || "").trim();
  if (!r || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    const res = await invoke("project_open", { root: r });
    info.value = res;
    input.value = "";
    showAdd.value = false;
    try {
      localStorage.setItem(LAST_KEY, res.root);
    } catch (_) {}
    if (!res.sectors.some((s) => s.id === selectedId.value)) {
      selectedId.value = res.sectors.length ? res.sectors[0].id : null;
    }
    projects.value = await invoke("projects_list");
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function refresh() {
  if (info.value) await openPath(info.value.root);
}

async function forgetCurrent() {
  if (!info.value) return;
  try {
    projects.value = await invoke("project_forget", { root: info.value.root });
    try {
      localStorage.removeItem(LAST_KEY);
    } catch (_) {}
    info.value = null;
    selectedId.value = null;
    if (projects.value.length) await openPath(projects.value[0].root);
  } catch (e) {
    error.value = String(e);
  }
}

onMounted(async () => {
  try {
    projects.value = await invoke("projects_list");
    let last = "";
    try {
      last = localStorage.getItem(LAST_KEY) || "";
    } catch (_) {}
    const pick =
      projects.value.find((p) => samePath(p.root, last)) || projects.value[0];
    if (pick) await openPath(pick.root);
  } catch (e) {
    error.value = String(e);
  }
});
</script>

<template>
  <div class="page map-page">
    <header class="page-head">
      <div>
        <h1>项目地图</h1>
        <p class="sub">板块绑定路径，改动与任务分支落在哪一屏可见</p>
      </div>
      <button
        v-if="info"
        class="btn btn-tonal"
        :disabled="busy"
        @click="refresh"
      >
        {{ busy ? "扫描中…" : "重新扫描" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <!-- 项目切换 -->
    <div v-if="projects.length" class="switch-row">
      <button
        v-for="p in projects"
        :key="p.root"
        class="pchip"
        :class="{ on: info && samePath(p.root, info.root) }"
        :title="p.root"
        :disabled="busy"
        @click="openPath(p.root)"
      >
        {{ p.name }}
      </button>
      <button class="pchip add" @click="showAdd = !showAdd">
        {{ showAdd ? "收起" : "＋ 添加项目" }}
      </button>
      <button v-if="info" class="pchip quiet" @click="forgetCurrent">
        移除
      </button>
    </div>

    <form
      v-if="showAdd || !info"
      class="add-row"
      @submit.prevent="openPath(input)"
    >
      <input
        v-model="input"
        class="control mono"
        placeholder="本地仓库路径，如 E:/path/to/repo"
        spellcheck="false"
        autocomplete="off"
      />
      <button
        class="btn btn-primary"
        :disabled="busy || !input.trim()"
        type="submit"
      >
        {{ busy ? "扫描中…" : "打开项目" }}
      </button>
    </form>

    <!-- 空状态 -->
    <section v-if="!info && !busy" class="panel intro">
      <h2>还没有项目</h2>
      <p>
        给一个本地仓库路径，CoLoop 会扫描目录生成板块地图，并把未提交改动与任务分支标在对应板块上。
      </p>
    </section>

    <template v-if="info">
      <!-- 仓库 -->
      <section class="panel repo">
        <div class="repo-main">
          <div class="repo-title">
            <span class="repo-name">{{ info.name }}</span>
            <span v-if="info.is_git" class="pill accent mono">
              {{ info.branch || "无分支" }}
            </span>
            <span v-if="info.main_branch && info.main_branch !== info.branch" class="pill neutral">
              主分支 {{ info.main_branch }}
            </span>
            <span v-if="info.dirty_total" class="pill warn">
              {{ info.dirty_total }} 处未提交
            </span>
          </div>
          <div class="repo-path mono">{{ info.root }}</div>
        </div>
        <div v-if="info.head_subject" class="repo-head">
          <span class="dot" aria-hidden="true"></span>
          <span class="head-subject">{{ info.head_subject }}</span>
          <span class="dim">{{ info.head_author }} · {{ ago(info.head_time) }}</span>
        </div>
        <div v-if="info.remote" class="repo-remote mono">{{ info.remote }}</div>
      </section>

      <p v-if="info.note" class="note">{{ info.note }}</p>

      <!-- 概览 -->
      <div class="stats">
        <div class="stat">
          <span class="num">{{ info.sectors.length }}</span>
          <span class="lab">板块</span>
        </div>
        <div class="stat">
          <span class="num">{{ info.total_files }}</span>
          <span class="lab">文件</span>
        </div>
        <div class="stat">
          <span class="num">{{ size(info.total_bytes) }}</span>
          <span class="lab">体积</span>
        </div>
        <div class="stat">
          <span class="num">{{ info.dirty_total }}</span>
          <span class="lab">未提交改动</span>
        </div>
      </div>

      <!-- 板块地图 -->
      <div class="group-label">
        <span>板块</span>
        <span class="legend">
          <span class="lg"><i class="sw busy"></i>有任务分支</span>
          <span class="lg"><i class="sw dirty"></i>有未提交改动</span>
          <span class="lg"><i class="sw idle"></i>空闲</span>
        </span>
      </div>

      <div class="map" role="list">
        <button
          v-for="s in info.sectors"
          :key="s.id"
          class="tile"
          role="listitem"
          :class="{ sel: selectedId === s.id }"
          :aria-pressed="selectedId === s.id"
          @click="selectedId = s.id"
        >
          <div class="tile-top">
            <span class="tile-name">{{ s.name }}</span>
            <span
              class="pill"
              :class="
                s.tasks.length ? 'accent' : s.dirty.length ? 'warn' : 'neutral'
              "
            >
              {{
                s.tasks.length
                  ? `${s.tasks.length} 个任务`
                  : s.dirty.length
                  ? `改动 ${s.dirty.length}`
                  : "空闲"
              }}
            </span>
          </div>
          <div class="tile-path mono">{{ s.paths[0] }}</div>
          <div class="bar" aria-hidden="true">
            <span
              v-for="(l, i) in s.langs"
              :key="l.name"
              :style="{ width: pct(l), background: color(i) }"
              :title="`${l.name} ${Math.round(l.share * 100)}%`"
            ></span>
            <span
              v-if="!s.langs.length"
              class="bar-empty"
            ></span>
          </div>
          <div class="tile-foot">
            <span>{{ s.files }} 文件</span>
            <span>{{ size(s.bytes) }}</span>
            <span class="dim">{{ s.langs[0]?.name || "—" }}</span>
          </div>
        </button>
      </div>

      <!-- 板块详情 -->
      <section v-if="sel" class="panel detail">
        <div class="detail-head">
          <div>
            <h3>{{ sel.name }}</h3>
            <span class="mono dim">{{
              sel.dir === "." ? "根目录直属文件" : sel.dir + "/"
            }}</span>
          </div>
          <span class="pill neutral">
            {{ sel.files }} 文件 · {{ size(sel.bytes) }}
          </span>
        </div>

        <div class="kv">
          <span class="k">绑定路径</span>
          <span class="v">
            <code v-for="p in sel.paths" :key="p" class="path-chip">{{ p }}</code>
          </span>
        </div>

        <div v-if="sel.langs.length" class="kv">
          <span class="k">构成</span>
          <span class="v langs">
            <span v-for="(l, i) in sel.langs" :key="l.name" class="lang">
              <i :style="{ background: color(i) }"></i>
              {{ l.name }}
              <span class="dim">{{ Math.round(l.share * 100) }}%</span>
            </span>
          </span>
        </div>

        <div v-if="sel.dirty.length" class="kv">
          <span class="k">未提交</span>
          <ul class="files">
            <li v-for="f in sel.dirty" :key="f" class="mono">
              <span class="wdot" aria-hidden="true"></span>{{ f }}
            </li>
          </ul>
        </div>

        <div v-if="sel.tasks.length" class="kv">
          <span class="k">任务分支</span>
          <div class="tasks">
            <div v-for="t in sel.tasks" :key="t.branch" class="task">
              <div class="task-top">
                <span class="mono branch">{{ t.branch }}</span>
                <span class="pill accent">领先 {{ t.ahead }}</span>
              </div>
              <div class="task-sub">
                {{ t.subject }} · {{ ago(t.time) }}
                <span v-if="t.worktree" class="mono"> · {{ t.worktree }}</span>
              </div>
              <div v-for="f in t.files" :key="f" class="task-file mono">
                {{ f }}
              </div>
            </div>
          </div>
        </div>

        <p v-if="!sel.dirty.length && !sel.tasks.length" class="quiet">
          没有未提交改动，也没有进行中的任务分支。
        </p>
      </section>

      <!-- 分支 -->
      <template v-if="info.is_git && info.branches.length">
        <div class="group-label"><span>分支</span></div>
        <section class="panel branches">
          <div v-for="b in info.branches" :key="b.name" class="brow">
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
            <span v-if="b.ahead" class="dim bmeta">领先 {{ b.ahead }}</span>
            <span v-if="b.changed" class="dim bmeta">改 {{ b.changed }} 文件</span>
            <span class="bsub">{{ b.subject || "（无提交）" }}</span>
            <span class="dim btime">{{ ago(b.time) }}</span>
          </div>
        </section>
      </template>
    </template>
  </div>
</template>

<style scoped>
.map-page {
  max-width: 960px;
}

.err {
  margin: 0 0 14px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--bad-soft);
  color: var(--bad);
  font-size: 12.5px;
  word-break: break-word;
  user-select: text;
}

/* ---------- 项目切换 ---------- */

.switch-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  margin-bottom: 12px;
}

.pchip {
  height: 28px;
  padding: 0 12px;
  border: none;
  border-radius: 8px;
  background: var(--surface);
  color: var(--text-2);
  font-size: 12.5px;
  font-weight: 500;
  transition: background 0.15s ease, color 0.15s ease;
}

.pchip:hover:not(:disabled) {
  background: var(--surface-2);
  color: var(--text);
}

.pchip.on {
  background: var(--accent-soft);
  color: var(--accent-text);
  font-weight: 600;
}

.pchip.add {
  background: transparent;
  color: var(--accent-text);
}

.pchip.add:hover {
  background: var(--accent-soft);
}

.pchip.quiet {
  margin-left: auto;
  background: transparent;
  color: var(--text-3);
}

.pchip.quiet:hover {
  color: var(--bad);
  background: var(--bad-soft);
}

.pchip:disabled {
  opacity: 0.5;
}

.add-row {
  display: flex;
  gap: 8px;
  margin-bottom: 14px;
}

.control {
  flex: 1;
  min-width: 0;
  height: 34px;
  padding: 0 12px;
  border: none;
  border-radius: 9px;
  background: var(--surface);
  color: var(--text);
  font-size: 13px;
  user-select: text;
  cursor: text;
  transition: box-shadow 0.15s ease, background 0.15s ease;
}

.control::placeholder {
  color: var(--text-3);
}

.control:focus {
  outline: none;
  background: var(--bg);
  box-shadow: 0 0 0 3px var(--accent-soft);
}

/* ---------- 空状态 ---------- */

.intro {
  padding: 26px 24px;
}

.intro h2 {
  margin: 0 0 6px;
  font-size: 18px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.intro p {
  margin: 0;
  font-size: 13px;
  color: var(--text-2);
  max-width: 520px;
}

/* ---------- 仓库卡 ---------- */

.repo {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 18px 20px;
}

.repo-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.repo-name {
  font-size: 19px;
  font-weight: 650;
  letter-spacing: -0.02em;
  margin-right: 2px;
}

.repo-path {
  margin-top: 2px;
  font-size: 12px;
  color: var(--text-2);
  word-break: break-all;
  user-select: text;
}

.repo-head {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 12.5px;
  color: var(--text);
  min-width: 0;
}

.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--accent);
  flex: none;
}

.head-subject {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dim {
  color: var(--text-3);
  flex: none;
}

.repo-remote {
  font-size: 11.5px;
  color: var(--text-3);
  word-break: break-all;
  user-select: text;
}

.note {
  margin: 12px 0 0;
  padding: 10px 14px;
  border-radius: 10px;
  background: var(--warn-soft);
  color: var(--warn);
  font-size: 12.5px;
}

/* ---------- 概览 ---------- */

.stats {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 10px;
  margin-top: 12px;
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

/* ---------- 板块地图 ---------- */

.group-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin: 22px 2px 9px;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-2);
  letter-spacing: 0.01em;
}

.legend {
  display: inline-flex;
  align-items: center;
  gap: 12px;
  font-weight: 500;
  color: var(--text-3);
  font-size: 11.5px;
}

.lg {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.sw {
  width: 8px;
  height: 8px;
  border-radius: 3px;
  display: inline-block;
}

.sw.busy {
  background: var(--accent);
}
.sw.dirty {
  background: var(--warn);
}
.sw.idle {
  background: var(--surface-2);
}

.map {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(206px, 1fr));
  gap: 10px;
}

.tile {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 14px 16px 12px;
  border: none;
  border-radius: 14px;
  background: var(--surface);
  color: var(--text);
  text-align: left;
  transition: background 0.15s ease;
}

.tile:hover {
  background: var(--surface-2);
}

.tile.sel {
  background: var(--accent-soft);
}

.tile-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.tile-name {
  font-size: 14px;
  font-weight: 600;
  letter-spacing: -0.01em;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tile-path {
  font-size: 11.5px;
  color: var(--text-2);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tile.sel .tile-path {
  color: var(--accent-text);
}

.bar {
  display: flex;
  gap: 3px;
  height: 4px;
  border-radius: 2px;
  overflow: hidden;
  margin-top: 2px;
}

.bar > span {
  display: block;
  height: 100%;
  border-radius: 2px;
  flex: none;
}

.bar-empty {
  flex: 1;
  background: var(--surface-2);
}

.tile-foot {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 11.5px;
  color: var(--text-2);
}

.tile-foot .dim {
  margin-left: auto;
}

/* ---------- 板块详情 ---------- */

.detail {
  margin-top: 12px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.detail-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.detail-head h3 {
  margin: 0 0 2px;
  font-size: 16px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.detail-head .dim {
  font-size: 11.5px;
  user-select: text;
}

.kv {
  display: grid;
  grid-template-columns: 76px 1fr;
  gap: 10px;
  align-items: start;
}

.kv .k {
  font-size: 12px;
  color: var(--text-2);
  padding-top: 2px;
}

.path-chip {
  display: inline-block;
  padding: 2px 8px;
  margin: 0 6px 4px 0;
  border-radius: 6px;
  background: var(--bg);
  font-family: var(--mono);
  font-size: 11.5px;
  color: var(--text);
  user-select: text;
}

.langs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 14px;
  font-size: 12.5px;
}

.lang {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.lang i {
  width: 8px;
  height: 8px;
  border-radius: 3px;
  display: inline-block;
}

/* 文件与任务列表在详情里用底色区分层次，不加边框 */
.files {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.files li {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 5px 10px;
  border-radius: 8px;
  background: var(--bg);
  font-size: 12px;
  color: var(--text);
  user-select: text;
}

.wdot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--warn);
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
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--bg);
}

.task-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.branch {
  font-size: 12.5px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.task-sub {
  font-size: 12px;
  color: var(--text-2);
}

.task-sub .mono {
  color: var(--text-3);
}

.task-file {
  font-size: 11.5px;
  color: var(--text-3);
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

/* ---------- 分支 ---------- */

.branches {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 12px;
}

.brow {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 8px;
  border-radius: 9px;
  font-size: 12.5px;
  min-width: 0;
}

.brow:hover {
  background: var(--surface-2);
}

.bname {
  font-size: 12.5px;
  font-weight: 550;
  flex: none;
  max-width: 190px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.bmeta {
  font-size: 11.5px;
}

.bsub {
  flex: 1;
  min-width: 0;
  color: var(--text-2);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.btime {
  font-size: 11.5px;
}
</style>
