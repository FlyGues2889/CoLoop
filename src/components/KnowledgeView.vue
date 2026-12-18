<script setup>
import { ref, computed, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";

const go = inject("go", () => {});

const projects = ref([]);
const root = ref("");
const items = ref([]);
const text = ref("");
const error = ref("");
const loading = ref(false);
const busy = ref(false);

const candidates = computed(() => items.value.filter((x) => x.status !== "confirmed"));
const confirmed = computed(() => items.value.filter((x) => x.status === "confirmed"));

function ago(ts) {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  if (isNaN(d)) return "";
  return d.toLocaleString("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

async function open(r) {
  root.value = r;
  error.value = "";
  loading.value = true;
  try {
    items.value = await invoke("knowledge_list", { root: r });
    try {
      localStorage.setItem("coloop.lastProject", r);
    } catch (_) {}
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function add() {
  if (!text.value.trim() || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    items.value = await invoke("knowledge_upsert", {
      root: root.value,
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
    items.value = await invoke("knowledge_upsert", {
      root: root.value,
      item: { ...it, status },
    });
  } catch (e) {
    error.value = String(e);
  }
}

async function remove(it) {
  try {
    items.value = await invoke("knowledge_delete", { root: root.value, id: it.id });
  } catch (e) {
    error.value = String(e);
  }
}

onMounted(async () => {
  try {
    projects.value = await invoke("projects_list");
    let last = "";
    try {
      last = localStorage.getItem("coloop.lastProject") || "";
    } catch (_) {}
    const pick =
      projects.value.find((p) => (p.root || "").toLowerCase() === last.toLowerCase()) ||
      projects.value[0];
    if (pick) await open(pick.root);
  } catch (e) {
    error.value = String(e);
  }
});
</script>

<template>
  <div class="page kb-page">
    <header class="page-head">
      <div>
        <h1>知识</h1>
        <p class="sub">项目记忆存在 .project-os/knowledge.json，随 Git 版本化；任务完成后自动追加候选条目，确认后才算数</p>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div v-if="!projects.length" class="empty-card">
      <p class="empty-title">还没有项目</p>
      <p class="empty-sub">项目记忆存放在项目目录内。先到「项目」页接入一个仓库。</p>
      <button class="btn btn-primary" style="margin-top: 14px" @click="go('projects')">去项目页</button>
    </div>

    <template v-else>
      <div class="chips" style="margin-bottom: 12px">
        <button
          v-for="p in projects"
          :key="p.root"
          class="chip-btn"
          :class="{ on: p.root === root }"
          @click="open(p.root)"
        >
          {{ p.name }}
        </button>
      </div>

      <section class="panel add-panel">
        <label class="flabel" for="kb-text">添加一条候选记忆</label>
        <div class="add-row">
          <textarea
            id="kb-text"
            v-model="text"
            class="input"
            rows="2"
            placeholder="例如：前端页面统一用 apple-design 风格，不使用边框线…"
          ></textarea>
          <button class="btn btn-primary" :disabled="!text.trim() || busy" @click="add">添加候选</button>
        </div>
      </section>

      <div class="group-label">
        <span>待确认候选</span>
        <span class="pill" :class="candidates.length ? 'warn' : 'neutral'">{{ candidates.length }}</span>
      </div>
      <p v-if="!candidates.length" class="quiet">没有待确认的候选条目。任务执行完成后会自动追加。</p>
      <section v-else class="panel list-panel">
        <div v-for="it in candidates" :key="it.id" class="kitem">
          <div class="grow">
            <p class="ktext">{{ it.text }}</p>
            <span class="tiny">{{ it.source === "manual" ? "手动添加" : "来自任务 " + (it.source || "—") }} · {{ ago(it.created_at) }}</span>
          </div>
          <button class="btn btn-tonal btn-sm" @click="setStatus(it, 'confirmed')">确认</button>
          <button class="btn btn-ghost btn-sm" @click="remove(it)">删除</button>
        </div>
      </section>

      <div class="group-label">
        <span>已确认（创建任务时可引用）</span>
        <span class="pill" :class="confirmed.length ? 'ok' : 'neutral'">{{ confirmed.length }}</span>
      </div>
      <p v-if="!confirmed.length" class="quiet">确认后的条目会固定下来，作为项目长期约定。</p>
      <section v-else class="panel list-panel">
        <div v-for="it in confirmed" :key="it.id" class="kitem">
          <div class="grow">
            <p class="ktext">{{ it.text }}</p>
            <span class="tiny">{{ it.source === "manual" ? "手动添加" : "来自任务 " + (it.source || "—") }} · {{ ago(it.created_at) }}</span>
          </div>
          <button class="btn btn-ghost btn-sm" @click="setStatus(it, 'candidate')">退回候选</button>
          <button class="btn btn-ghost btn-sm" @click="remove(it)">删除</button>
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
  flex-direction: column;
  gap: 8px;
}

.add-row {
  display: flex;
  gap: 8px;
  align-items: flex-end;
}

.add-row .input {
  flex: 1;
  min-width: 0;
}

.group-label {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 22px 2px 9px;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-2);
}

.quiet {
  margin: 0;
  padding: 4px 4px 0;
  font-size: 12.5px;
  color: var(--text-2);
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
  padding: 10px 10px 9px;
  border-radius: 10px;
}

.kitem:hover {
  background: var(--surface-2);
}

.ktext {
  margin: 0 0 4px;
  font-size: 13px;
  line-height: 1.55;
  word-break: break-word;
  user-select: text;
}
</style>
