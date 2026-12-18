<script setup>
import { ref, computed, watch, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const proj = inject("project");
const go = inject("go", () => {});

const items = ref([]);
const text = ref("");
const error = ref("");
const busy = ref(false);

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
  error.value = "";
  try {
    items.value = await invoke("knowledge_list", { root: r });
  } catch (e) {
    error.value = String(e);
  }
}

async function add() {
  if (!text.value.trim() || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    items.value = await invoke("knowledge_upsert", {
      root: proj.root,
      item: { id: "", text: text.value.trim(), status: "candidate", source: "manual" },
    });
    text.value = "";
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function setStatus(it, status) {
  try {
    items.value = await invoke("knowledge_upsert", { root: proj.root, item: { ...it, status } });
  } catch (e) {
    error.value = String(e);
  }
}

async function remove(it) {
  try {
    items.value = await invoke("knowledge_delete", { root: proj.root, id: it.id });
  } catch (e) {
    error.value = String(e);
  }
}

watch(() => proj.root, (r) => load(r), { immediate: true });
</script>

<template>
  <div class="page kb-page">
    <header class="page-head">
      <h1>知识</h1>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div v-if="!proj.root" class="empty-card">
      <p class="empty-title">还没有项目</p>
      <p class="empty-sub">从左上角选择或添加项目</p>
      <div class="empty-actions">
        <button class="btn btn-primary" @click="go('map')">
          <span class="msr" aria-hidden="true">map</span>去地图
        </button>
      </div>
    </div>

    <template v-else>
      <section class="panel add-panel">
        <textarea
          v-model="text"
          class="input"
          rows="2"
          aria-label="添加候选"
          placeholder="写一条项目约定"
        ></textarea>
        <button class="btn btn-primary add-btn" :disabled="!text.trim() || busy" @click="add">
          <span class="msr" aria-hidden="true">add</span>添加候选
        </button>
      </section>

      <div class="group-label">
        <span>待确认</span>
        <span class="pill" :class="candidates.length ? 'warn' : 'neutral'">{{ candidates.length }}</span>
      </div>
      <p v-if="!candidates.length" class="quiet">暂无候选</p>
      <section v-else class="panel list-panel">
        <div v-for="it in candidates" :key="it.id" class="kitem">
          <div class="grow">
            <p class="ktext">{{ it.text }}</p>
            <span class="tiny">{{ sourceLabel(it) }} · {{ when(it.created_at) }}</span>
          </div>
          <button class="btn btn-tonal btn-sm" @click="setStatus(it, 'confirmed')">
            <span class="msr" aria-hidden="true">check</span>确认
          </button>
          <button class="btn btn-ghost btn-sm" @click="remove(it)">
            <span class="msr" aria-hidden="true">delete</span>删除
          </button>
        </div>
      </section>

      <div class="group-label">
        <span>已确认</span>
        <span class="pill" :class="confirmed.length ? 'ok' : 'neutral'">{{ confirmed.length }}</span>
      </div>
      <p v-if="!confirmed.length" class="quiet">暂无已确认</p>
      <section v-else class="panel list-panel">
        <div v-for="it in confirmed" :key="it.id" class="kitem">
          <div class="grow">
            <p class="ktext">{{ it.text }}</p>
            <span class="tiny">{{ sourceLabel(it) }} · {{ when(it.created_at) }}</span>
          </div>
          <button class="btn btn-ghost btn-sm" @click="setStatus(it, 'candidate')">
            <span class="msr" aria-hidden="true">undo</span>退回候选
          </button>
          <button class="btn btn-ghost btn-sm" @click="remove(it)">
            <span class="msr" aria-hidden="true">delete</span>删除
          </button>
        </div>
      </section>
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
