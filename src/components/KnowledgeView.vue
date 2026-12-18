<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import M3PageHeader from "./m3/M3PageHeader.vue";
import M3Button from "./m3/M3Button.vue";
import M3Card from "./m3/M3Card.vue";
import M3EmptyState from "./m3/M3EmptyState.vue";
import M3Pill from "./m3/M3Pill.vue";
import M3SectionLabel from "./m3/M3SectionLabel.vue";
import M3LoadingOverlay from "./m3/M3LoadingOverlay.vue";
import { showError } from "../composables/useSnackbar.js";

const proj = inject("project");
const go = inject("go", () => {});

const items = ref([]);
const text = ref("");
const busy = ref(false);
const loading = ref(false);

const candidates = computed(() => items.value.filter((x) => x.status !== "confirmed"));
const confirmed = computed(() => items.value.filter((x) => x.status === "confirmed"));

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
      item: { id: "", text: text.value.trim(), status: "candidate", source: "manual" },
    });
    text.value = "";
  } catch (e) {
    showError(e);
  } finally {
    busy.value = false;
  }
}

async function setStatus(it, status) {
  try {
    items.value = await invoke("knowledge_upsert", { root: proj.root, item: { ...it, status } });
  } catch (e) {
    showError(e);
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
    <M3PageHeader title="知识" />

    <M3EmptyState v-if="!proj.root" title="还没有项目">
      <M3Button variant="filled" icon="map" @click="go('map')">去地图</M3Button>
    </M3EmptyState>

    <template v-else>
      <M3Card class="add-panel">
        <textarea
          v-model="text"
          class="input"
          rows="2"
          aria-label="添加候选"
          placeholder="写一条项目约定"
        ></textarea>
        <M3Button
          class="add-btn"
          variant="filled"
          icon="add"
          :disabled="!text.trim() || busy"
          :loading="busy"
          @click="add"
        >添加候选</M3Button>
      </M3Card>

      <M3SectionLabel>
        待确认
        <template #trailing>
          <M3Pill :tone="candidates.length ? 'warn' : 'neutral'">{{ candidates.length }}</M3Pill>
        </template>
      </M3SectionLabel>
      <p v-if="!candidates.length" class="quiet">暂无候选</p>
      <M3Card v-else class="list-panel" pad="10px">
        <div v-for="it in candidates" :key="it.id" class="kitem">
          <div class="grow">
            <p class="ktext">{{ it.text }}</p>
            <span class="tiny">{{ sourceLabel(it) }} · {{ when(it.created_at) }}</span>
          </div>
          <M3Button variant="tonal" size="sm" icon="check" @click="setStatus(it, 'confirmed')">确认</M3Button>
          <M3Button variant="text" size="sm" icon="delete" @click="remove(it)">删除</M3Button>
        </div>
      </M3Card>

      <M3SectionLabel>
        已确认
        <template #trailing>
          <M3Pill :tone="confirmed.length ? 'ok' : 'neutral'">{{ confirmed.length }}</M3Pill>
        </template>
      </M3SectionLabel>
      <p v-if="!confirmed.length" class="quiet">暂无已确认</p>
      <M3Card v-else class="list-panel" pad="10px">
        <div v-for="it in confirmed" :key="it.id" class="kitem">
          <div class="grow">
            <p class="ktext">{{ it.text }}</p>
            <span class="tiny">{{ sourceLabel(it) }} · {{ when(it.created_at) }}</span>
          </div>
          <M3Button variant="text" size="sm" icon="undo" @click="setStatus(it, 'candidate')">退回候选</M3Button>
          <M3Button variant="text" size="sm" icon="delete" @click="remove(it)">删除</M3Button>
        </div>
      </M3Card>
    </template>
  </div>
</template>

<style scoped>
.kb-page {
  max-width: 880px;
}

.add-panel {
  display: flex;
  align-items: flex-end;
  gap: 8px;
}

.add-panel .input {
  flex: 1;
  min-width: 0;
}

.add-btn {
  flex: none;
}

.list-panel {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px;
}

.kitem {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px;
  border-radius: var(--r-lg);
  transition: background var(--dur-effects) var(--ease-effects);
}

.kitem:hover {
  background: var(--surface-container-high);
}

.ktext {
  margin: 0 0 3px;
  font-size: 13.5px;
  line-height: 1.55;
  word-break: break-word;
  user-select: text;
}
</style>
