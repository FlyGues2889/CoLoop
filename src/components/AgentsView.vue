<script setup>
import { ref, onMounted, computed, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import SecurityView from "./SecurityView.vue";
import AgentLogo from "./AgentLogo.vue";
import M3PageHeader from "./m3/M3PageHeader.vue";
import M3Button from "./m3/M3Button.vue";
import M3Card from "./m3/M3Card.vue";
import M3Pill from "./m3/M3Pill.vue";
import M3IconButton from "./m3/M3IconButton.vue";
import M3LoadingOverlay from "./m3/M3LoadingOverlay.vue";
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
      x.id === a.id ? { ...x, ok: res.ok, checked_at: ts } : x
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
    <M3LoadingOverlay :show="loading" label="正在加载 Agent…" />
    <M3PageHeader title="Agent">
      <template #actions>
        <M3Button variant="tonal" icon="health_and_safety" :loading="anyRunning" :disabled="anyRunning" @click="runAll">
          {{ anyRunning ? "自检中" : "全部自检" }}
        </M3Button>
      </template>
    </M3PageHeader>

    <div class="stack">
      <M3Card
        v-for="(a, i) in agents"
        :key="a.id"
        class="agent-card"
        :style="{ '--ai': i }"
        :variant="openId === a.id ? 'elevated' : 'filled'"
        pad="10px 14px 10px 12px"
      >
        <div class="row">
          <button
            class="agent-main grow"
            :aria-expanded="openId === a.id"
            @click="toggle(a.id)"
          >
            <span class="glyph" aria-hidden="true"><AgentLogo :agent="a.id" :size="26" /></span>
            <span class="meta grow">
              <span class="name-row">
                <span class="name">{{ a.display }}</span>
                <M3Pill
                  v-if="models[a.id]?.effective || a.model"
                  class="model-pill"
                  tone="neutral"
                  mono
                  :title="[models[a.id]?.label, models[a.id]?.note].filter(Boolean).join(' · ') || models[a.id]?.model || ''"
                >
                  {{ models[a.id]?.effective || a.model }}
                </M3Pill>
                <M3Pill
                  v-else-if="models[a.id] && !models[a.id].ok"
                  tone="neutral"
                  :title="models[a.id].note || ''"
                >
                  模型未知
                </M3Pill>
              </span>
              <span class="tiny mono path">{{ a.bin }}</span>
            </span>
          </button>

          <M3Pill :tone="status(a).cls">
            <span v-if="running[a.id]" class="dot accent pulse" aria-hidden="true"></span>
            {{ status(a).text }}
          </M3Pill>

          <M3Button
            variant="tonal"
            size="sm"
            icon="fact_check"
            :loading="running[a.id]"
            :disabled="running[a.id] || !a.exists"
            @click="runOne(a)"
          >
            {{ running[a.id] ? "自检中" : "自检" }}
          </M3Button>
          <M3IconButton
            :icon="openId === a.id ? 'close' : 'expand_more'"
            :label="openId === a.id ? `收起 ${a.display} 自检详情` : `展开 ${a.display} 自检详情`"
            @click="toggle(a.id)"
          />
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
                  <M3Pill :tone="p.passed ? 'ok' : 'bad'">{{ p.passed ? "通过" : "未通过" }}</M3Pill>
                </div>
                <div class="pdetail">{{ p.detail }}</div>
              </div>
            </div>
            <p class="tiny">最近自检 {{ fmt(checks[a.id].ts) }}</p>
          </template>

          <p v-else class="quiet">还没有自检记录</p>
        </div>
      </M3Card>
    </div>

    <SecurityView embedded />
  </div>
</template>

<style scoped>
.agents-page {
  max-width: 940px;
}

.agent-card {
  transition: background var(--dur-expressive-default-effects) var(--ease-expressive-default-effects);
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
  font-size: 15px;
  line-height: 22px;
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

.dot {
  width: 8px;
  height: 8px;
  flex: none;
  margin-top: 5px;
  border-radius: 50%;
  background: var(--outline);
}

.dot.ok {
  background: var(--tertiary);
}

.dot.bad {
  background: var(--error);
}

.dot.accent {
  background: var(--primary);
  margin-top: 0;
}

.probe-text {
  flex: 1;
  min-width: 0;
}

.pname {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  font-weight: 600;
}

.pdetail {
  margin-top: 3px;
  font-size: 12px;
  line-height: 1.5;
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
  font-size: 13px;
  color: var(--on-surface-variant);
}
</style>
