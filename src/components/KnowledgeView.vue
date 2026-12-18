<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import M3PageHeader from "./m3/M3PageHeader.vue";
import M3Button from "./m3/M3Button.vue";
import M3Card from "./m3/M3Card.vue";
import M3Chip from "./m3/M3Chip.vue";
import M3EmptyState from "./m3/M3EmptyState.vue";
import M3Pill from "./m3/M3Pill.vue";
import M3IconButton from "./m3/M3IconButton.vue";
import M3SectionLabel from "./m3/M3SectionLabel.vue";
import M3LoadingOverlay from "./m3/M3LoadingOverlay.vue";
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
  try {
    items.value = await invoke("knowledge_upsert", {
      root: proj.root,
      item: { id: "", text: text.value.trim(), kind: kind.value, source: "manual" },
    });
    text.value = "";
  } catch (e) {
    showError(e);
  } finally {
    busy.value = false;
  }
}

async function remove(it) {
  try {
    items.value = await invoke("knowledge_delete", { root: proj.root, id: it.id });
  } catch (e) {
    showError(e);
  }
}

watch(() => proj.root, (r) => load(r), { immediate: true });
</script>

<template>
  <div class="page kb-page">
    <M3LoadingOverlay :show="loading" label="正在加载知识库…" />
    <M3PageHeader title="知识库" />

    <M3EmptyState v-if="!proj.root" icon="folder_open" title="还没有项目" sub="先在项目选择器里选择一个本机文件夹" fill>
      <M3Button variant="filled" icon="map" @click="go('map')">去地图</M3Button>
    </M3EmptyState>

    <template v-else>
      <p class="kb-intro">
        存放这个项目的共同规范和共识；每次派发任务都会随任务书交给 Agent 遵守。
      </p>

      <M3Card class="add-panel">
        <textarea
          v-model="text"
          class="input"
          rows="2"
          aria-label="添加知识库条目"
          placeholder="写一条项目规范或共识，例如：提交前先跑一遍测试"
        ></textarea>
        <div class="add-foot">
          <div class="chips" role="group" aria-label="条目分类">
            <M3Chip
              v-for="k in ['norm', 'consensus']"
              :key="k"
              :selected="kind === k"
              :icon="KINDS[k].icon"
              @click="kind = k"
            >{{ KINDS[k].label }}</M3Chip>
          </div>
          <M3Button
            class="add-btn"
            variant="filled"
            icon="add"
            :disabled="!text.trim() || busy"
            :loading="busy"
            @click="add"
          >添加</M3Button>
        </div>
      </M3Card>

      <div class="kb-bar">
        <div class="chips" role="group" aria-label="筛选知识库">
          <M3Chip
            v-for="f in FILTERS"
            :key="f.id"
            :selected="filter === f.id"
            :icon="f.icon"
            :count="counts[f.id]"
            @click="filter = f.id"
          >{{ f.label }}</M3Chip>
        </div>
      </div>

      <M3SectionLabel>
        {{ filter === "all" ? "全部条目" : KINDS[filter].label }}
        <template #trailing>
          <M3Pill :tone="shown.length ? 'ok' : 'neutral'">{{ shown.length }}</M3Pill>
        </template>
      </M3SectionLabel>

      <p v-if="!shown.length" class="quiet">
        {{ filter === "all" ? "知识库还是空的，先写一条项目规范或共识吧" : `暂无${KINDS[filter].label}` }}
      </p>
      <M3Card v-else class="list-panel" pad="10px">
        <TransitionGroup name="list" tag="div" class="klist">
          <div v-for="it in shown" :key="it.id" class="kitem">
            <span class="kicon msr" :class="{ consensus: normKind(it.kind) === 'consensus' }" aria-hidden="true">
              {{ KINDS[normKind(it.kind)].icon }}
            </span>
            <div class="grow">
              <p class="ktext">{{ it.text }}</p>
              <span class="tiny">
                {{ KINDS[normKind(it.kind)].label }} · {{ sourceLabel(it) }} · {{ when(it.created_at) }}
              </span>
            </div>
            <M3IconButton icon="delete" size="xs" label="删除" @click="remove(it)" />
          </div>
        </TransitionGroup>
      </M3Card>

      <p class="tiny kb-hint">
        任务完成时生成的知识候选会显示在对应任务的详情里，确认后才写入知识库。
      </p>
    </template>
  </div>
</template>

<style scoped>
.kb-page {
  max-width: 880px;
}

.kb-intro {
  margin: -8px 0 14px;
  font-size: 13px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.add-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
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
  transition: background var(--dur-effects) var(--ease-effects);
}

.kitem:hover {
  background: var(--surface-container-high);
}

.kicon {
  flex: none;
  width: 28px;
  height: 28px;
  border-radius: var(--r-sm);
  background: var(--primary-container);
  color: var(--on-primary-container);
  font-size: 17px;
}

.kicon.consensus {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.ktext {
  margin: 0 0 3px;
  font-size: 13.5px;
  line-height: 1.55;
  word-break: break-word;
  user-select: text;
}

.kb-hint {
  margin-top: 14px;
}
</style>