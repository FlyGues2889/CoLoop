<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import LoadingOverlay from "./LoadingOverlay.vue";
import AppDialog from "./AppDialog.vue";
import { showError } from "../composables/useSnackbar.js";

const proj = inject("project");
const go = inject("go", () => {});

/* 知识库：存放项目共同规范和共识，派发任务时随任务书交给 Agent 遵守 */
const KINDS = {
  norm: { label: "规范", icon: "rule" },
  consensus: { label: "共识", icon: "handshake" },
};
const FILTERS = [
  { id: "all", label: "全部", icon: "apps" },
  { id: "norm", label: "规范", icon: "rule" },
  { id: "consensus", label: "共识", icon: "handshake" },
];

const items = ref([]);
const text = ref("");
const kind = ref("norm");
const filter = ref("all");
const busy = ref(false);
const loading = ref(false);
const confirmDel = ref(null);

function normKind(k) {
  return k === "consensus" ? "consensus" : "norm";
}

const counts = computed(() => {
  const c = { all: items.value.length, norm: 0, consensus: 0 };
  for (const it of items.value) c[normKind(it.kind)] += 1;
  return c;
});

const shown = computed(() =>
  filter.value === "all"
    ? items.value
    : items.value.filter((x) => normKind(x.kind) === filter.value)
);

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

async function load(r) {
  if (!r) {
    items.value = [];
    return;
  }
  loading.value = true;
  try {
    items.value = await invoke("knowledge_list", { root: r });
  } catch (e) {
    showError(e);
  } finally {
    loading.value = false;
  }
}

async function add() {
  if (!text.value.trim() || busy.value) return;
  busy.value = true;
  const addedKind = kind.value;
  try {
    items.value = await invoke("knowledge_upsert", {
      root: proj.root,
      item: { id: "", text: text.value.trim(), kind: addedKind, source: "manual" },
    });
    text.value = "";
    /* 当前筛选看不到刚添加的条目时，自动切到对应分类，避免以为没加上 */
    if (filter.value !== "all" && filter.value !== addedKind) filter.value = addedKind;
  } catch (e) {
    showError(e);
  } finally {
    busy.value = false;
  }
}

function remove(it) {
  if (!it) return;
  confirmDel.value = { id: it.id, text: it.text };
}

async function doRemove() {
  const target = confirmDel.value;
  confirmDel.value = null;
  if (!target) return;
  try {
    items.value = await invoke("knowledge_delete", { root: proj.root, id: target.id });
  } catch (e) {
    showError(e);
  }
}

watch(() => proj.root, (r) => load(r), { immediate: true });
</script>

<template>
  <div class="page kb-page">
    <LoadingOverlay :show="loading" label="正在加载知识库…" />
    <PageHeader title="知识库" />

    <EmptyState
      v-if="!proj.root"
      icon="folder_open"
      title="还没有项目"
      sub="先在项目选择器里选择一个本机文件夹"
      fill
    >
      <m3e-button variant="filled" @click="go('map')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">map</span>
        去地图
      </m3e-button>
    </EmptyState>

    <template v-else>
      <p class="kb-intro">
        存放这个项目的共同规范和共识；每次派发任务都会随任务书交给 Agent 遵守。
      </p>

      <m3e-card>
<div class="add-panel">
        <m3e-textarea
          class="add-input"
          label="添加知识库条目"
          hide-label
          variant="filled"
          :rows="2"
          :value="text"
          placeholder="写一条项目规范或共识，例如：提交前先跑一遍测试"
          @input="text = $event.target.value"
        ></m3e-textarea>
        <div class="add-foot">
          <m3e-filter-chip-set aria-label="条目分类" @change="kind = $event.target.value">
            <m3e-filter-chip
              v-for="k in ['norm', 'consensus']"
              :key="k"
              :value="k"
              :selected="kind === k"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ KINDS[k].icon }}</span>
              {{ KINDS[k].label }}
            </m3e-filter-chip>
          </m3e-filter-chip-set>
          <m3e-button
            class="add-btn"
            variant="filled"
            :disabled="!text.trim() || busy"
            @click="add"
          >
            <span
              class="material-symbols-rounded"
              slot="icon"
              :class="{ spin: busy }"
              aria-hidden="true"
            >{{ busy ? "progress_activity" : "add" }}</span>
            添加
          </m3e-button>
        </div>
      </div></m3e-card>

      <div class="kb-bar">
        <m3e-filter-chip-set aria-label="筛选知识库" @change="filter = $event.target.value">
          <m3e-filter-chip
            v-for="f in FILTERS"
            :key="f.id"
            :value="f.id"
            :selected="filter === f.id"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ f.icon }}</span>
            {{ f.label }} · {{ counts[f.id] }}
          </m3e-filter-chip>
        </m3e-filter-chip-set>
      </div>

      <SectionLabel :title="filter === 'all' ? '全部条目' : KINDS[filter].label">
        <template #trailing>
          <StatusChip :tone="shown.length ? 'ok' : 'neutral'">{{ shown.length }}</StatusChip>
        </template>
      </SectionLabel>

      <p v-if="!shown.length" class="quiet">
        {{ filter === "all" ? "知识库还是空的，先写一条项目规范或共识吧" : `暂无${KINDS[filter].label}` }}
      </p>
      <m3e-card v-else>
<div class="list-panel">
        <TransitionGroup name="list" tag="div" class="klist">
          <div v-for="it in shown" :key="it.id" class="kitem">
            <span
              class="kicon"
              :class="{ consensus: normKind(it.kind) === 'consensus' }"
              aria-hidden="true"
            >
              <span class="material-symbols-rounded" aria-hidden="true">{{ KINDS[normKind(it.kind)].icon }}</span>
            </span>
            <div class="grow">
              <p class="ktext">{{ it.text }}</p>
              <span class="tiny">
                {{ KINDS[normKind(it.kind)].label }} · {{ sourceLabel(it) }} · {{ when(it.created_at) }}
              </span>
            </div>
            <m3e-icon-button aria-label="删除" title="删除" size="extra-small" @click="remove(it)">
              <span class="material-symbols-rounded" aria-hidden="true">delete</span>
            </m3e-icon-button>
          </div>
        </TransitionGroup>
      </div></m3e-card>

      <p class="tiny kb-hint">
        任务完成时生成的知识候选会显示在对应任务的详情里，确认后才写入知识库。
      </p>
    </template>

    <AppDialog
      :open="!!confirmDel"
      alert
      dismissible
      max-width="460px"
      @close="confirmDel = null"
    >
      <template #header>
        <div class="dlg-title">删除知识条目</div>
      </template>
      <p class="del-text">{{ confirmDel ? confirmDel.text : "" }}</p>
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
/* 全局 .quiet 为 13px，这里统一回 M3E 字阶（Body medium 14/20） */
.quiet {
  font-size: 14px;
  line-height: 20px;
}

.kb-page {
  max-width: 880px;
}

.kb-intro {
  margin: -8px 0 14px;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.add-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px;
}

.add-input {
  --m3e-form-field-container-color: var(--surface-container-highest);
}

.add-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}

.add-btn {
  flex: none;
}

.kb-bar {
  margin-top: 14px;
}

.list-panel {
  display: block;
  padding: 10px;
}

.klist {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.kitem {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 12px;
  border-radius: var(--r-lg);
  transition: background var(--spring-effects);
}

.kitem:hover {
  background: var(--surface-container-high);
}

.kicon {
  flex: none;
  width: 28px;
  height: 28px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-sm);
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.kicon .material-symbols-rounded {
  font-size: 18px;
}

.kicon.consensus {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.ktext {
  margin: 0 0 3px;
  font-size: 14px;
  line-height: 20px;
  word-break: break-word;
  user-select: text;
}

.kb-hint {
  margin-top: 14px;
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
.del-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
  word-break: break-word;
  user-select: text;
}
</style>
