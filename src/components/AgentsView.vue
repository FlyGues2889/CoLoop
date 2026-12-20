<script setup>
import { ref, onMounted, computed, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import SecurityView from "./SecurityView.vue";
import AgentLogo from "./AgentLogo.vue";
import PageHeader from "./PageHeader.vue";
import StatusChip from "./StatusChip.vue";
import LoadingOverlay from "./LoadingOverlay.vue";
import PageFab from "./PageFab.vue";
import { showError } from "../composables/useSnackbar.js";

const proj = inject("project", null);
const agents = ref([]);
const checks = ref({});
const models = ref({});
const running = ref({});
const openId = ref(null);
const loading = ref(false);

function fmt(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return ts;
  return d.toLocaleString("zh-CN", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function status(a) {
  if (running.value[a.id]) return { cls: "accent", text: "自检中" };
  if (!a.exists) return { cls: "neutral", text: "未安装" };
  if (a.ok === true) return { cls: "ok", text: "可控" };
  if (a.expired) return { cls: "warn", text: "已过期" };
  if (a.ok === false) return { cls: "bad", text: "未通过" };
  return { cls: "neutral", text: "未自检" };
}

async function loadModels() {
  await Promise.all(
    agents.value.map(async (a) => {
      if (!a.exists) return;
      try {
        const m = await invoke("agent_models", {
          agent: a.id,
          refresh: false,
          root: proj?.root || null,
        });
        models.value = { ...models.value, [a.id]: m };
      } catch (e) {
        models.value = {
          ...models.value,
          [a.id]: { ok: false, note: String(e), effective: null },
        };
      }
    })
  );
}

async function refresh() {
  loading.value = true;
  try {
    agents.value = await invoke("list_agents");
    for (const a of agents.value) {
      const rec = await invoke("last_check", { agent: a.id });
      if (rec) checks.value = { ...checks.value, [a.id]: rec };
    }
    await loadModels();
  } catch (e) {
    showError(e);
  } finally {
    loading.value = false;
  }
}

async function runOne(a, expand = true) {
  if (running.value[a.id]) return;
  running.value = { ...running.value, [a.id]: true };
  try {
    const res = await invoke("run_check", { agent: a.id, root: proj?.root || null });
    const ts = new Date().toISOString();
    checks.value = { ...checks.value, [a.id]: { ts, check: res } };
    agents.value = agents.value.map((x) =>
      x.id === a.id ? { ...x, ok: res.ok, expired: false, checked_at: ts } : x
    );
    if (expand) openId.value = a.id;
  } catch (e) {
    showError(`${a.display} 自检失败：${e}`);
  } finally {
    running.value = { ...running.value, [a.id]: false };
  }
}

const anyRunning = computed(() => Object.values(running.value).some(Boolean));

async function runAll() {
  if (anyRunning.value) return;
  for (const a of agents.value) {
    if (a.exists) await runOne(a, false);
  }
}

function toggle(id) {
  openId.value = openId.value === id ? null : id;
}

onMounted(refresh);
</script>

<template>
  <div class="page agents-page">
    <LoadingOverlay :show="loading" label="正在加载 Agent…" />
    <PageHeader title="Agent" />

    <!-- 右下角 FAB：主动作（全部自检，medium） -->
    <PageFab v-if="agents.length">
      <m3e-fab
        variant="primary"
        :disabled="anyRunning"
        :aria-label="anyRunning ? '自检中' : '全部自检'"
        :title="anyRunning ? '自检中' : '全部自检'"
        @click="runAll"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: anyRunning }"
          aria-hidden="true"
        >{{ anyRunning ? "progress_activity" : "health_and_safety" }}</span>
      </m3e-fab>
    </PageFab>

    <div class="stack">
      <m3e-card
        v-for="a in agents"
        :key="a.id"
        :variant="openId === a.id ? 'elevated' : 'filled'"
      >
<div class="agent-card">
        <div class="agent-row">
          <button class="agent-main grow" :aria-expanded="openId === a.id" @click="toggle(a.id)">
            <span class="glyph" aria-hidden="true"><AgentLogo :agent="a.id" :size="26" /></span>
            <span class="meta grow">
              <span class="name-row">
                <span class="name">{{ a.display }}</span>
                <StatusChip
                  v-if="models[a.id]?.effective || a.model"
                  class="model-pill"
                  tone="neutral"
                  mono
                  :title="
                    [models[a.id]?.label, models[a.id]?.note].filter(Boolean).join(' · ') ||
                    models[a.id]?.model ||
                    ''
                  "
                >
                  {{ models[a.id]?.effective || a.model }}
                </StatusChip>
                <StatusChip
                  v-else-if="models[a.id] && !models[a.id].ok"
                  tone="neutral"
                  :title="models[a.id].note || ''"
                >
                  模型未知
                </StatusChip>
              </span>
              <span class="tiny mono path">{{ a.bin }}</span>
            </span>
          </button>

          <StatusChip
            :tone="status(a).cls"
            :title="a.expired ? '自检已超过 7 天，请重新自检' : ''"
          >
            <span v-if="running[a.id]" class="dot accent pulse" aria-hidden="true"></span>
            {{ status(a).text }}
          </StatusChip>

          <m3e-button
            variant="filled"
            size="extra-small"
            :disabled="running[a.id] || !a.exists"
            @click="runOne(a)"
          >
            <span
              class="material-symbols-rounded"
              slot="icon"
              :class="{ spin: running[a.id] }"
              aria-hidden="true"
            >{{ running[a.id] ? "progress_activity" : "fact_check" }}</span>
            {{ running[a.id] ? "自检中" : "自检" }}
          </m3e-button>
          <m3e-icon-button
            variant="standard"
            :aria-label="openId === a.id ? `收起 ${a.display} 自检详情` : `展开 ${a.display} 自检详情`"
            @click="toggle(a.id)"
          >
            <span class="material-symbols-rounded" aria-hidden="true">{{ openId === a.id ? "close" : "expand_more" }}</span>
          </m3e-icon-button>
        </div>

        <div v-if="openId === a.id || running[a.id]" class="probes">
          <p v-if="running[a.id]" class="probing">
            <span class="dot accent pulse" aria-hidden="true"></span>
            正在自检…
          </p>

          <template v-else-if="checks[a.id]">
            <div v-for="p in checks[a.id].check.probes" :key="p.name" class="probe">
              <span class="dot" :class="p.passed ? 'ok' : 'bad'" aria-hidden="true"></span>
              <div class="probe-text">
                <div class="pname">
                  {{ p.name }}
                  <StatusChip :tone="p.passed ? 'ok' : 'bad'">{{ p.passed ? "通过" : "未通过" }}</StatusChip>
                </div>
                <div class="pdetail">{{ p.detail }}</div>
              </div>
            </div>
            <p class="tiny">
              最近自检 {{ fmt(checks[a.id].ts) }}
              <span v-if="a.expired" class="expired-note">· 已过期，请重新自检</span>
            </p>
          </template>

          <p v-else class="quiet">还没有自检记录</p>
        </div>
      </div></m3e-card>
    </div>

    <SecurityView embedded />
  </div>
</template>

<style scoped>
/* 全局 .quiet 为 13px，这里统一回 M3E 字阶（Body medium 14/20） */
.quiet {
  font-size: 14px;
  line-height: 20px;
}

.agents-page {
  padding-bottom: 96px;
}
.agents-page {
  max-width: 940px;
}

.agent-card {
  display: block;
  padding: 10px 14px 10px 12px;
}

.agent-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.agent-main {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 4px 6px;
  border: none;
  border-radius: var(--r-lg);
  background: transparent;
  text-align: left;
}

.glyph {
  width: 40px;
  height: 40px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  padding: 6px;
}

.meta {
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.name-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 8px;
  min-width: 0;
}

.model-pill {
  max-width: 300px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.name {
  font-size: 16px;
  line-height: 24px;
  font-weight: 600;
}

.path {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.probes {
  margin-top: 6px;
  padding: 4px 48px 6px 58px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.probe {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
}

.probe .dot {
  margin-top: 5px;
}

.probe-text {
  flex: 1;
  min-width: 0;
}

.pname {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.pdetail {
  margin-top: 3px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  word-break: break-word;
  user-select: text;
}

.probing {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  padding: 6px 4px;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.expired-note {
  color: var(--on-warn-container);
  font-weight: 600;
}

.spin {
  animation: agent-spin 0.9s linear infinite;
}

@keyframes agent-spin {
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
