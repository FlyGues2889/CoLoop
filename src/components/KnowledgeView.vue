<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import PageHeader from "./PageHeader.vue";
import EmptyState from "./EmptyState.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import ItemArrow from "./ItemArrow.vue";
import AppDialog from "./AppDialog.vue";
import MarkdownView from "./MarkdownView.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { entryOf, scanProject } from "../composables/useProjectScan.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  writeCached,
  fetchKnowledgeList,
} from "../composables/useInvokeCache.js";
import { sectorDisplayName } from "../sectorLayout.js";
import { markdownToPlain } from "../lib/markdown.js";

const proj = inject("project");
const go = inject("go", () => {});

const sectors = computed(() => entryOf(proj.root)?.info?.sectors || []);
function sectorName(id) {
  return sectorDisplayName(sectors.value, id) || id;
}
function ensureSectors(r) {
  if (!r || entryOf(r)?.info) return;
  scanProject(r).catch(() => {});
}

/* 知识库：存放项目共同规范和共识，派发任务时随任务书交给 Agent 遵守 */
const KINDS = {
  norm: { label: "规范", icon: "rule" },
  consensus: { label: "共识", icon: "handshake" },
};
const FILTERS = [
  { id: "all", label: "全部", icon: "apps" },
  { id: "norm", label: "规范", icon: "rule" },
  { id: "consensus", label: "共识", icon: "handshake" },
  { id: "review", label: "待复核", icon: "pending_actions" },
];
const SORTS = [
  { id: "new", label: "最近添加", icon: "schedule" },
  { id: "old", label: "最早添加", icon: "history" },
];

const items = ref([]);
const search = ref("");
const filter = ref("all");
const sortBy = ref("new");
const selectedId = ref("");
const loading = ref(false);
const refreshing = ref(false);
const saving = ref(false);

const detail = ref(null); // 详情弹窗中的条目
const editor = ref(null); // { base: 原条目 | null, text, kind }
const confirmDel = ref(null);

/* 每个条目的「更多」菜单：点菜单项后先关掉菜单，再执行对应操作 */
const menuEls = new Map();
function setMenu(id, el) {
  if (el) menuEls.set(id, el);
  else menuEls.delete(id);
}
function hideMenus() {
  for (const el of menuEls.values()) el.hide?.();
}

function normKind(k) {
  return k === "consensus" ? "consensus" : "norm";
}

function when(ts) {
  if (!ts) return "";
  return new Date(ts * 1000).toLocaleString("zh-CN", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function sourceLabel(it) {
  return it.source === "manual" ? "手动添加" : `来自任务 ${it.source || "—"}`;
}

const counts = computed(() => {
  const c = { all: items.value.length, norm: 0, consensus: 0, review: 0 };
  for (const it of items.value) {
    c[normKind(it.kind)] += 1;
    if (it.needs_review) c.review += 1;
  }
  return c;
});

const shown = computed(() => {
  const q = search.value.trim().toLowerCase();
  const list = items.value.filter((it) => {
    const k = normKind(it.kind);
    if (filter.value === "review") {
      if (!it.needs_review) return false;
    } else if (filter.value !== "all" && k !== filter.value) return false;
    if (!q) return true;
    return `${it.text}\n${KINDS[k].label}\n${sourceLabel(it)}\n${it.sector_id ? sectorName(it.sector_id) : ""}`.toLowerCase().includes(q);
  });
  return list.slice().sort((a, b) => {
    const d = (a.created_at || 0) - (b.created_at || 0);
    return sortBy.value === "old" ? d : -d;
  });
});

const emptyState = computed(() => {
  if (search.value.trim()) {
    return { icon: "search_off", title: "没有匹配的条目", sub: "" };
  }
  if (!items.value.length) {
    return { icon: "library_books", title: "暂无知识条目", sub: "" };
  }
  if (filter.value === "review") {
    return { icon: "task_alt", title: "没有待复核的条目", sub: "" };
  }
  if (filter.value !== "all") {
    return { icon: "filter_alt_off", title: `暂无${KINDS[filter.value].label}条目`, sub: "" };
  }
  return { icon: "library_books", title: "暂无知识条目", sub: "" };
});

function cacheItems(r) {
  if (r) writeCached(cacheKey.knowledgeList(r), items.value);
}

async function load(r, { manual = false } = {}) {
  if (!r) {
    items.value = [];
    return;
  }
  ensureSectors(r);
  if (!manual) {
    const hit = peekCached(cacheKey.knowledgeList(r), CACHE_TTL.knowledge);
    if (hit !== undefined) {
      items.value = hit || [];
      loading.value = false;
      return;
    }
  }
  if (manual) refreshing.value = true;
  else loading.value = true;
  try {
    const list = await fetchKnowledgeList(r, { force: manual });
    if (proj.root === r) items.value = list || [];
  } catch (e) {
    showError(e);
  } finally {
    loading.value = false;
    refreshing.value = false;
  }
}

/* 列表项被选中（点击）时打开详情弹窗；关闭弹窗时同时清掉选中态 */
function pickItem(id) {
  hideMenus();
  const it = items.value.find((x) => x.id === id);
  if (!it) return;
  selectedId.value = it.id;
  detail.value = it;
}

function closeDetail() {
  detail.value = null;
  selectedId.value = "";
}

function openAdd() {
  editor.value = {
    base: null,
    text: "",
    kind: filter.value === "consensus" ? "consensus" : "norm",
    sectorId: "",
  };
}

function openEdit(it) {
  hideMenus();
  if (!it) return;
  if (detail.value) closeDetail();
  editor.value = { base: it, text: it.text, kind: normKind(it.kind), sectorId: it.sector_id || "" };
}

function editFromDetail() {
  if (detail.value) openEdit(detail.value);
}

/* 保存后若当前筛选 / 搜索看不到该条目，自动切到能看到它的状态 */
function revealAfterSave(text, kind) {
  if (filter.value !== "all" && filter.value !== kind) filter.value = kind;
  const q = search.value.trim().toLowerCase();
  if (q && !text.toLowerCase().includes(q) && !KINDS[kind].label.toLowerCase().includes(q)) {
    search.value = "";
  }
}

async function saveEditor() {
  const e = editor.value;
  if (!e || saving.value) return;
  const text = e.text.trim();
  if (!text) return;
  saving.value = true;
  try {
    const sectorId = e.sectorId || "";
    const item = e.base
      ? { ...e.base, text, kind: e.kind, sector_id: sectorId || null }
      : { id: "", text, kind: e.kind, source: "manual", sector_id: sectorId || null, needs_review: false };
    items.value = await invoke("knowledge_upsert", { root: proj.root, item });
    cacheItems(proj.root);
    const wasEdit = !!e.base;
    editor.value = null;
    if (wasEdit) {
      if (detail.value?.id === item.id) detail.value = items.value.find((x) => x.id === item.id) || null;
      showSnackbar("已保存");
    } else {
      revealAfterSave(text, e.kind);
      showSnackbar("已添加到知识库");
    }
  } catch (err) {
    showError(err);
  } finally {
    saving.value = false;
  }
}

async function toggleKind(it) {
  hideMenus();
  if (!it) return;
  const next = normKind(it.kind) === "norm" ? "consensus" : "norm";
  try {
    items.value = await invoke("knowledge_upsert", {
      root: proj.root,
      item: { ...it, kind: next },
    });
    cacheItems(proj.root);
    if (detail.value?.id === it.id) {
      detail.value = items.value.find((x) => x.id === it.id) || null;
    }
    revealAfterSave(it.text, next);
    showSnackbar(`已转为${KINDS[next].label}`);
  } catch (e) {
    showError(e);
  }
}

async function markReviewed(it) {
  hideMenus();
  if (!it || !it.needs_review) return;
  try {
    items.value = await invoke("knowledge_upsert", {
      root: proj.root,
      item: { ...it, needs_review: false, review_note: null },
    });
    cacheItems(proj.root);
    if (detail.value?.id === it.id) {
      detail.value = items.value.find((x) => x.id === it.id) || null;
    }
    showSnackbar("已标为已复核");
  } catch (e) {
    showError(e);
  }
}

async function duplicate(it) {
  hideMenus();
  if (!it) return;
  const kind = normKind(it.kind);
  try {
    items.value = await invoke("knowledge_upsert", {
      root: proj.root,
      item: { id: "", text: it.text, kind, source: "manual", sector_id: it.sector_id || null, needs_review: false },
    });
    cacheItems(proj.root);
    revealAfterSave(it.text, kind);
    showSnackbar("已复制为新条目");
  } catch (e) {
    showError(e);
  }
}

function askRemove(it) {
  hideMenus();
  if (!it) return;
  confirmDel.value = { id: it.id, text: it.text };
}

async function doRemove() {
  const target = confirmDel.value;
  confirmDel.value = null;
  if (!target) return;
  try {
    items.value = await invoke("knowledge_delete", { root: proj.root, id: target.id });
    cacheItems(proj.root);
    if (detail.value?.id === target.id) closeDetail();
    showSnackbar("已删除");
  } catch (e) {
    showError(e);
  }
}

watch(() => proj.root, (r) => load(r), { immediate: true });
</script>

<template>
  <div class="page kb-page" :class="{ 'fixed-layout': !!proj.root }">
    <PageHeader title="知识库" />

    <!-- 右下角 FAB：主动作（添加条目）在上，辅助动作（刷新）其次 -->
    <PageFab v-if="proj.root">
      <m3e-fab
        variant="primary"
        :disabled="loading"
        aria-label="添加知识条目"
        title="添加知识条目"
        @click="openAdd"
      >
        <span class="material-symbols-rounded" aria-hidden="true">add</span>
      </m3e-fab>
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="refreshing"
        :aria-label="refreshing ? '刷新中' : '刷新知识库'"
        :title="refreshing ? '刷新中' : '刷新知识库'"
        @click="load(proj.root, { manual: true })"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: refreshing }"
          aria-hidden="true"
        >{{ refreshing ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <EmptyState
      v-if="!proj.root"
      icon="folder_open"
      title="暂无项目"
      brand
      fill
    >
      <m3e-button variant="filled" @click="go('map')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">map</span>
        打开地图
      </m3e-button>
    </EmptyState>

    <PageSkeleton v-else-if="loading" variant="knowledge" />

    <template v-else>
      <!-- 搜索 / 筛选 / 排序：与任务页一致 -->
      <div class="kb-tools">
        <div class="list-tools">
          <m3e-search-bar
            class="kb-search"
            clearable
            clear-label="清空搜索"
            @input="search = $event.target.value"
            @clear="search = ''"
          >
            <span slot="leading" class="material-symbols-rounded kb-search-ic" aria-hidden="true">search</span>
            <input
              slot="input"
              aria-label="搜索知识库"
              placeholder="搜索知识库"
              autocomplete="off"
              autocorrect="off"
              autocapitalize="off"
              spellcheck="false"
              :value="search"
              @input="search = $event.target.value"
            />
          </m3e-search-bar>
        </div>

        <div class="filter-row" role="toolbar" aria-label="知识库筛选与排序">
          <m3e-button-group
            class="filter-group"
            variant="connected"
            size="extra-small"
            aria-label="按类型筛选知识库"
            @change="filter = $event.target.dataset.filter || filter"
          >
            <m3e-button
              v-for="f in FILTERS"
              :key="f.id"
              :variant="filter === f.id ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              :data-filter="f.id"
              :selected="filter === f.id"
              :aria-label="`${f.label} · ${counts[f.id]}`"
              :title="`${f.label} · ${counts[f.id]}`"
            >
              <span class="material-symbols-rounded" aria-hidden="true">{{ f.icon }}</span>
              {{ f.label }}
              <span class="fcnt">{{ counts[f.id] }}</span>
            </m3e-button>
          </m3e-button-group>
          <span class="grow"></span>
          <m3e-button-group
            class="sort-group"
            variant="connected"
            size="extra-small"
            aria-label="知识库排序"
            @change="sortBy = $event.target.dataset.sort || sortBy"
          >
            <m3e-button
              v-for="o in SORTS"
              :key="o.id"
              :variant="sortBy === o.id ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              :data-sort="o.id"
              :selected="sortBy === o.id"
              :aria-label="o.label"
              :title="o.label"
            >
              <span class="material-symbols-rounded" aria-hidden="true">{{ o.icon }}</span>
              {{ o.label }}
            </m3e-button>
          </m3e-button-group>
        </div>
      </div>

      <!-- 列表：条目正文最多 3 行，点击打开详情弹窗，右侧「更多」提供操作菜单 -->
      <div class="kb-list-wrap">
        <EmptyState
          v-if="!shown.length"
          :icon="emptyState.icon"
          :title="emptyState.title"
          :sub="emptyState.sub"
        />
        <m3e-selection-list
          v-else
          variant="segmented"
          hide-selection-indicator
          class="kb-list"
          aria-label="知识库条目"
          @change="pickItem($event.target.value)"
        >
          <m3e-list-option
            v-for="it in shown"
            :key="it.id"
            :value="it.id"
            :selected="selectedId === it.id"
            class="kb-item nav-item"
          >
            <span class="kb-item-top">
              <span
                class="kb-kind"
                :class="{ consensus: normKind(it.kind) === 'consensus' }"
                aria-hidden="true"
              >
                <span class="material-symbols-rounded" aria-hidden="true">{{ KINDS[normKind(it.kind)].icon }}</span>
              </span>
              <span class="kb-text">{{ markdownToPlain(it.text) }}</span>
              <span class="kb-more">
                <m3e-icon-button
                  variant="standard"
                  size="small"
                  aria-label="更多操作"
                  title="更多操作"
                  @click.stop
                  @keydown.stop
                >
                  <m3e-menu-trigger :for="`kb-menu-${it.id}`">
                    <span class="material-symbols-rounded" aria-hidden="true">more_vert</span>
                  </m3e-menu-trigger>
                </m3e-icon-button>
                <ItemArrow />
              </span>
            </span>
            <span slot="supporting-text" class="kb-meta">
              <span>{{ KINDS[normKind(it.kind)].label }}</span>
              <span v-if="it.sector_id" class="kb-meta-sector">· 板块：{{ sectorName(it.sector_id) }}</span>
              <span v-else>· 全项目通用</span>
              <span v-if="it.needs_review" class="kb-review-badge">待复核</span>
              <span>· {{ sourceLabel(it) }}</span>
              <span v-if="it.created_at">· {{ when(it.created_at) }}</span>
            </span>
          </m3e-list-option>
        </m3e-selection-list>
      </div>

      <!-- 条目操作菜单：查看详情 / 编辑 / 转换分类 / 复制为新条目 / 删除 -->
      <m3e-menu
        v-for="it in items"
        :id="`kb-menu-${it.id}`"
        :key="`kb-menu-${it.id}`"
        :ref="(el) => setMenu(it.id, el)"
        position-x="before"
        position-y="below"
      >
        <m3e-menu-item @click="pickItem(it.id)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item @click="openEdit(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">edit</span>
          编辑
        </m3e-menu-item>
        <m3e-menu-item @click="toggleKind(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">swap_horiz</span>
          {{ normKind(it.kind) === "norm" ? "转为共识" : "转为规范" }}
        </m3e-menu-item>
        <m3e-menu-item v-if="it.needs_review" @click="markReviewed(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">task_alt</span>
          标为已复核
        </m3e-menu-item>
        <m3e-menu-item @click="duplicate(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制为新条目
        </m3e-menu-item>
        <m3e-menu-gap></m3e-menu-gap>
        <m3e-menu-item @click="askRemove(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">delete</span>
          删除
        </m3e-menu-item>
      </m3e-menu>
    </template>

    <!-- 详情弹窗：完整内容 -->
    <AppDialog :open="!!detail" dismissible min-width="480px" max-width="560px" @close="closeDetail">
      <template #header>
        <div class="dlg-title">{{ detail ? KINDS[normKind(detail.kind)].label : "知识条目" }}</div>
        <div v-if="detail" class="dlg-sub">
          {{ sourceLabel(detail) }}<template v-if="detail.created_at"> · {{ when(detail.created_at) }}</template>
        </div>
      </template>
      <div v-if="detail" class="kb-detail-meta">
        <span v-if="detail.sector_id">板块：{{ sectorName(detail.sector_id) }}</span>
        <span v-else>全项目通用</span>
        <span v-if="detail.needs_review" class="kb-review-badge">待复核</span>
      </div>
      <div v-if="detail?.needs_review && detail.review_note" class="kb-review-note">
        <span class="material-symbols-rounded" aria-hidden="true">info</span>
        <MarkdownView :source="detail.review_note" inline />
      </div>
      <MarkdownView v-if="detail" class="kb-detail-text" :source="detail.text" />
      <template #actions>
        <m3e-button v-if="detail?.needs_review" variant="tonal" @click="markReviewed(detail)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">task_alt</span>
          标为已复核
        </m3e-button>
        <m3e-button variant="text" @click="closeDetail">关闭</m3e-button>
        <m3e-button variant="filled" @click="editFromDetail">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
          编辑
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 添加 / 编辑弹窗 -->
    <AppDialog :open="!!editor" dismissible min-width="480px" max-width="560px" @close="editor = null">
      <template #header>
        <div class="dlg-title">{{ editor?.base ? "编辑知识条目" : "添加知识条目" }}</div>
      </template>
      <div v-if="editor" class="kb-form">
        <m3e-button-group
          class="kb-kind-group"
          variant="connected"
          size="small"
          aria-label="条目分类"
          @change="editor.kind = $event.target.dataset.kind || editor.kind"
        >
          <m3e-button
            v-for="k in ['norm', 'consensus']"
            :key="k"
            variant="tonal"
            size="small"
            toggle
            :data-kind="k"
            :selected="editor.kind === k"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ KINDS[k].icon }}</span>
            {{ KINDS[k].label }}
          </m3e-button>
        </m3e-button-group>
        <m3e-textarea
          class="kb-form-text"
          label="条目内容"
          hide-label
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :rows="5"
          :value="editor.text"
          placeholder="例如：提交前运行全部测试"
          @input="editor.text = $event.target.value"
        ></m3e-textarea>
        <m3e-form-field class="kb-sector-field">
          <label slot="label" for="kb-sector-select">所属板块</label>
          <m3e-select
            id="kb-sector-select"
            :value="editor.sectorId"
            @change="editor.sectorId = $event.target.value"
          >
            <m3e-option value="" :selected="editor.sectorId === ''">全项目通用</m3e-option>
            <m3e-option
              v-for="s in sectors"
              :key="s.id"
              :value="s.id"
              :selected="editor.sectorId === s.id"
            >{{ s.name }}（{{ s.dir === "." ? ".\\" : s.dir }}）</m3e-option>
          </m3e-select>
        </m3e-form-field>
        <p v-if="editor.base" class="tiny kb-form-meta">
          来源：{{ sourceLabel(editor.base) }}<template v-if="editor.base.created_at"> · 添加于 {{ when(editor.base.created_at) }}</template>
        </p>
      </div>
      <template #actions>
        <m3e-button variant="text" @click="editor = null">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!editor?.text?.trim() || saving"
          @click="saveEditor"
        >
          <span
            class="material-symbols-rounded"
            slot="icon"
            :class="{ spin: saving }"
            aria-hidden="true"
          >{{ saving ? "progress_activity" : editor?.base ? "save" : "add" }}</span>
          {{ editor?.base ? "保存" : "添加" }}
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 删除确认 -->
    <AppDialog
      :open="!!confirmDel"
      alert
      dismissible
      min-width="420px"
      max-width="460px"
      @close="confirmDel = null"
    >
      <template #header>
        <div class="dlg-title">删除知识条目</div>
      </template>
      <MarkdownView class="del-text" :source="confirmDel ? confirmDel.text : ''" />
      <template #actions>
        <m3e-button variant="text" @click="confirmDel = null">
          <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="filled" @click="doRemove">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
          <m3e-dialog-action return-value="delete">删除</m3e-dialog-action>
        </m3e-button>
      </template>
    </AppDialog>
  </div>
</template>

<style scoped>
/* 固定布局：页头、搜索与筛选不动，列表独立滚动（与任务页一致） */
.kb-page.fixed-layout {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding-bottom: 0;
}

.kb-page.fixed-layout > * {
  flex: none;
}

/* 列表占据剩余高度，独立滚动 */
.kb-page.fixed-layout > .kb-list-wrap {
  flex: 1 1 0;
}

.kb-list-wrap {
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding-right: 2px;
  padding-bottom: 14px;
}

@container stage (max-width: 620px) {
  .kb-page.fixed-layout {
    height: auto;
    display: block;
    overflow: visible;
    padding-bottom: 64px;
  }

  .kb-page.fixed-layout .kb-list-wrap {
    overflow: visible;
    padding-bottom: 0;
  }
}

/* 列表工具区：搜索行 + 分类筛选一行 + 排序一行 */
.kb-tools {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-bottom: 12px;
  min-width: 0;
}

.list-tools {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.kb-search {
  flex: 1;
  min-width: 0;
  --m3e-search-bar-container-color: var(--surface-container-high);
  --m3e-search-bar-container-height: 48px;
}

.kb-search-ic {
  font-size: 22px;
  color: var(--on-surface-variant);
}

.filter-row {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.filter-row m3e-button-group {
  --m3e-button-extra-small-container-height: 32px;
  --m3e-button-extra-small-leading-space: 8px;
  --m3e-button-extra-small-trailing-space: 8px;
  --m3e-button-extra-small-icon-label-space: 3px;
  --m3e-button-extra-small-icon-size: 16px;
  --m3e-button-extra-small-label-text-font-size: 12px;
  --m3e-button-extra-small-label-text-line-height: 16px;
}

.filter-row .fcnt {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  margin-left: 5px;
  padding: 0 4px;
  border-radius: var(--r-full);
  background: color-mix(in srgb, currentColor 14%, transparent);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
}

.filter-row m3e-button {
  --m3e-button-height: 32px;
  --m3e-button-padding-inline-start: 6px;
  --m3e-button-padding-inline-end: 6px;
  --m3e-button-hero-icon-size: 18px;
}

.filter-row .sort-group m3e-button {
  --m3e-button-selected-container-color: var(--primary);
  --m3e-button-selected-label-text-color: var(--on-primary);
  --m3e-button-selected-icon-color: var(--on-primary);
  --m3e-button-hover-selected-label-text-color: var(--on-primary);
  --m3e-button-hover-selected-icon-color: var(--on-primary);
  --m3e-button-hover-selected-state-layer-color: var(--on-primary);
  --m3e-button-focus-selected-label-text-color: var(--on-primary);
  --m3e-button-focus-selected-icon-color: var(--on-primary);
  --m3e-button-focus-selected-state-layer-color: var(--on-primary);
  --m3e-button-pressed-selected-label-text-color: var(--on-primary);
  --m3e-button-pressed-selected-icon-color: var(--on-primary);
  --m3e-button-pressed-selected-state-layer-color: var(--on-primary);
}

.filter-row m3e-button .material-symbols-rounded {
  font-size: 18px;
}

/* 知识列表：分段列表，容器色 / 形状 / 文本色 / 选中态都走 m3e 的 list 令牌 */
.kb-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
  --m3e-list-item-selected-container-color: var(--secondary-container);
  --m3e-list-item-selected-label-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-supporting-text-color: var(--on-secondary-container);
  --m3e-list-item-selected-trailing-color: var(--on-secondary-container);
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
  --m3e-list-item-tracking: normal;
}

.kb-item {
  flex: none;
  cursor: pointer;
}

.kb-item-top {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
}

.kb-kind {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  margin-top: -1px;
  line-height: 1;
  border-radius: 999px;
  color: var(--primary);
  background: color-mix(in srgb, currentColor 12%, transparent);
}

.kb-kind.consensus {
  color: var(--tertiary);
}

.kb-kind .material-symbols-rounded {
  font-size: 14px;
}

/* 条目正文最多显示 3 行，完整内容点开弹窗查看 */
.kb-text {
  flex: 1;
  min-width: 0;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 3;
  overflow: hidden;
  white-space: pre-wrap;
  word-break: break-word;
  font-size: 14px;
  line-height: 20px;
}

.kb-more {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  margin: -6px -8px -6px 0;
}

.kb-meta {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px;
  min-width: 0;
  margin-top: 4px;
  font-size: 12px;
  line-height: 16px;
}

/* 详情弹窗正文 */
.kb-detail-text {
  margin: 0;
  padding: 12px 14px;
  border-radius: var(--r-md);
  background: var(--well);
  font-size: 14px;
  line-height: 20px;
  word-break: break-word;
  user-select: text;
}

/* 添加 / 编辑弹窗 */
.kb-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.kb-form-text {
  --m3e-form-field-container-color: var(--surface-container-highest);
}

.kb-form-meta {
  margin: 0;
}

.kb-sector-field {
  width: 100%;
  --m3e-form-field-container-color: var(--surface-container-highest);
}

.kb-kind-group {
  align-self: flex-start;
}

.kb-review-badge {
  display: inline-block;
  padding: 0 6px;
  border-radius: var(--r-full);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
}

.kb-detail-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.kb-review-note {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  margin: 0 0 8px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 18px;
}

.kb-review-note .material-symbols-rounded {
  font-size: 15px;
  margin-top: 1px;
}

.del-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
  word-break: break-word;
  user-select: text;
}

.spin {
  animation: kb-spin 0.9s linear infinite;
}

@keyframes kb-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>