<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const proj = inject("project");
const go = inject("go", () => {});

const info = ref(null);
const input = ref("");
const busy = ref(false);
const adding = ref(false);
const error = ref("");
const selectedId = ref(null);

const PALETTE = ["#3b5bd9", "#00838a", "#c26a00", "#8e44c9", "#2e7d32"];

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

async function scan() {
  const r = proj.root;
  if (!r || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    const res = await invoke("project_open", { root: r });
    info.value = res;
    if (!res.sectors.some((s) => s.id === selectedId.value)) {
      selectedId.value = res.sectors.length ? res.sectors[0].id : null;
    }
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

watch(
  () => proj.root,
  (r) => {
    info.value = null;
    selectedId.value = null;
    if (r) scan();
  },
  { immediate: true }
);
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
        </div>
        <div class="repo-path mono">{{ info.root }}</div>
        <div v-if="info.head_subject" class="repo-head">
          <span class="dot" aria-hidden="true"></span>
          <span class="head-subject">{{ info.head_subject }}</span>
          <span class="tiny">{{ info.head_author }} · {{ ago(info.head_time) }}</span>
        </div>
      </section>

      <p v-if="info.note" class="note">{{ info.note }}</p>

      <div class="stats map-stats">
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
          <span class="lab">未提交</span>
        </div>
      </div>

      <!-- 板块 -->
      <div class="group-label">
        <span>板块</span>
      </div>
      <div class="map">
        <button
          v-for="s in info.sectors"
          :key="s.id"
          class="tile"
          :class="{ sel: selectedId === s.id }"
          :aria-pressed="selectedId === s.id"
          @click="selectedId = s.id"
        >
          <div class="tile-top">
            <span class="tile-name">{{ s.name }}</span>
            <span
              class="pill"
              :class="s.tasks.length ? 'accent' : s.dirty.length ? 'warn' : 'neutral'"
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
            ></span>
            <span v-if="!s.langs.length" class="bar-empty"></span>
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
            <span class="mono tiny">{{ sel.dir === "." ? "根目录" : sel.dir + "/" }}</span>
          </div>
          <span class="pill neutral">{{ sel.files }} 文件 · {{ size(sel.bytes) }}</span>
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
              <span class="muted">{{ Math.round(l.share * 100) }}%</span>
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
              <div class="row">
                <span class="mono branch">{{ t.branch }}</span>
                <span class="pill accent">领先 {{ t.ahead }}</span>
              </div>
              <div class="task-sub">{{ t.subject }} · {{ ago(t.time) }}</div>
              <div v-for="f in t.files" :key="f" class="task-file mono">{{ f }}</div>
            </div>
          </div>
        </div>

        <p v-if="!sel.dirty.length && !sel.tasks.length" class="quiet">无改动，无任务分支</p>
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

.map-stats {
  margin-top: 12px;
}

.map {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(204px, 1fr));
  gap: 10px;
}

.tile {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 16px 16px 14px;
  border: none;
  border-radius: var(--r-xl);
  background: var(--surface-container);
  color: var(--on-surface);
  text-align: left;
  transition: background var(--dur-effects) var(--ease-effects),
    transform var(--dur-spatial-fast) var(--ease-spatial-fast);
}

.tile:hover {
  background: var(--surface-container-high);
}

.tile:active {
  transform: scale(0.97);
}

.tile.sel {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
}

.tile-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.tile-name {
  font-size: 15px;
  line-height: 22px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tile-path {
  font-size: 12px;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tile.sel .tile-path,
.tile.sel .tile-foot,
.tile.sel .dim {
  color: var(--on-secondary-container);
  opacity: 0.78;
}

.bar {
  display: flex;
  gap: 3px;
  height: 4px;
  border-radius: var(--r-full);
  overflow: hidden;
  margin-top: 2px;
}

.bar > span {
  display: block;
  height: 100%;
  border-radius: var(--r-full);
  flex: none;
}

.bar-empty {
  flex: 1;
  background: var(--outline-variant);
  opacity: 0.5;
}

.tile-foot {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--on-surface-variant);
}

.tile-foot .dim {
  margin-left: auto;
  color: inherit;
}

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
  font-size: 18px;
  line-height: 24px;
  font-weight: 600;
}

.kv {
  display: grid;
  grid-template-columns: 76px 1fr;
  gap: 10px;
  align-items: start;
}

.kv .k {
  font-size: 12px;
  line-height: 22px;
  color: var(--on-surface-variant);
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
  background: var(--warn-container);
  outline: 2px solid var(--on-warn-container);
  outline-offset: -1px;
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
