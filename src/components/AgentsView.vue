<script setup>
import { ref, onMounted, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";

const agents = ref([]);
const checks = ref({});
const running = ref({});
const openId = ref(null);
const error = ref("");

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

async function refresh() {
  try {
    agents.value = await invoke("list_agents");
    for (const a of agents.value) {
      const rec = await invoke("last_check", { agent: a.id });
      if (rec) checks.value = { ...checks.value, [a.id]: rec };
    }
  } catch (e) {
    error.value = String(e);
  }
}

async function runOne(a) {
  if (running.value[a.id]) return;
  error.value = "";
  running.value = { ...running.value, [a.id]: true };
  try {
    const res = await invoke("run_check", { agent: a.id });
    const ts = new Date().toISOString();
    checks.value = { ...checks.value, [a.id]: { ts, check: res } };
    agents.value = agents.value.map((x) =>
      x.id === a.id ? { ...x, ok: res.ok, checked_at: ts } : x
    );
    openId.value = a.id;
  } catch (e) {
    error.value = `${a.display} 自检失败：${e}`;
  } finally {
    running.value = { ...running.value, [a.id]: false };
  }
}

async function runAll() {
  if (anyRunning()) return;
  for (const a of agents.value) {
    if (a.exists) await runOne(a);
  }
}

const anyRunning = computed(() => Object.values(running.value).some(Boolean));

function toggle(id) {
  openId.value = openId.value === id ? null : id;
}

onMounted(refresh);
</script>

<template>
  <div class="page">
    <header class="page-head">
      <div>
        <h1>Agent</h1>
        <p class="sub">派发前必须通过三项安全自检：权限回调、防篡改、绕过探测</p>
      </div>
      <button class="btn btn-tonal" :disabled="anyRunning" @click="runAll">
        <span v-if="anyRunning" class="dot accent pulse" aria-hidden="true"></span>
        {{ anyRunning ? "自检中…" : "全部自检" }}
      </button>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="stack">
      <section
        v-for="a in agents"
        :key="a.id"
        class="agent-card"
        :class="{ open: openId === a.id }"
      >
        <div class="agent-row">
          <button
            class="agent-main"
            :aria-expanded="openId === a.id"
            @click="toggle(a.id)"
          >
            <span class="glyph" aria-hidden="true">{{ a.display.slice(0, 1) }}</span>
            <span class="meta">
              <span class="name">{{ a.display }}</span>
              <span class="path mono">{{ a.bin }}</span>
            </span>
          </button>

          <span class="pill" :class="status(a).cls">
            <span
              v-if="running[a.id]"
              class="dot accent pulse"
              aria-hidden="true"
            ></span>
            {{ status(a).text }}
          </span>

          <button
            class="btn btn-tonal btn-sm"
            :disabled="running[a.id] || !a.exists"
            @click="runOne(a)"
          >
            {{ running[a.id] ? "探测中…" : "自检" }}
          </button>
        </div>

        <div v-if="openId === a.id || running[a.id]" class="probes">
          <p v-if="running[a.id]" class="probing">
            <span class="dot accent pulse" aria-hidden="true"></span>
            正在探测三项：权限回调 · 防篡改 · 绕过
          </p>

          <template v-else-if="checks[a.id]">
            <div
              v-for="p in checks[a.id].check.probes"
              :key="p.name"
              class="probe"
            >
              <span class="dot" :class="p.passed ? 'ok' : 'bad'" aria-hidden="true"></span>
              <div class="probe-text">
                <div class="pname">
                  {{ p.name }}
                  <span class="pstate">{{ p.passed ? "通过" : "未通过" }}</span>
                </div>
                <div class="pdetail">{{ p.detail }}</div>
              </div>
            </div>
            <p class="stamp">最近自检 {{ fmt(checks[a.id].ts) }}</p>
          </template>

          <p v-else class="empty">
            还没有自检记录。点右侧「自检」运行权限回调、防篡改、绕过三项探测。
          </p>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.agent-card {
  background: var(--surface);
  border-radius: var(--radius);
  padding: 6px 8px 6px 6px;
  transition: background 0.15s ease;
}

.agent-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 6px 6px 4px;
}

.agent-main {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 6px 8px;
  border: none;
  border-radius: 10px;
  background: transparent;
  text-align: left;
  transition: background 0.15s ease;
}

.agent-main:hover {
  background: var(--hover);
}

.glyph {
  width: 34px;
  height: 34px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--accent-text);
  font-size: 14px;
  font-weight: 700;
  letter-spacing: -0.01em;
}

.meta {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.name {
  font-size: 14px;
  font-weight: 600;
  letter-spacing: -0.01em;
}

.path {
  font-size: 11.5px;
  color: var(--text-2);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 100%;
}

.probes {
  padding: 6px 10px 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.probe {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  background: var(--bg);
  border-radius: 10px;
  padding: 10px 12px;
}

.dot {
  width: 8px;
  height: 8px;
  flex: none;
  margin-top: 5px;
  border-radius: 50%;
  background: var(--text-3);
}

.dot.ok {
  background: var(--ok);
}

.dot.bad {
  background: var(--bad);
}

.dot.accent {
  background: var(--accent);
}

.probe-text {
  flex: 1;
  min-width: 0;
}

.pname {
  font-size: 12.5px;
  font-weight: 600;
  display: flex;
  align-items: center;
  gap: 8px;
}

.pstate {
  font-size: 11px;
  font-weight: 600;
  color: var(--text-2);
}

.pdetail {
  margin-top: 2px;
  font-size: 12px;
  line-height: 1.45;
  color: var(--text-2);
  word-break: break-word;
  user-select: text;
}

.stamp {
  margin: 2px 4px 0;
  font-size: 11.5px;
  color: var(--text-2);
}

.empty {
  margin: 4px 2px 6px;
  font-size: 12.5px;
  color: var(--text-2);
}

.probing {
  margin: 0 2px;
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--text-2);
  padding: 8px 2px;
}

.probing .dot {
  margin-top: 0;
}

.err {
  margin: 0 0 12px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--bad-soft);
  color: var(--bad);
  font-size: 12.5px;
}
</style>
