<script setup>
import { ref, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";

const paths = ref(null);
const agents = ref([]);
const askTimeout = ref(60);
const savedHint = ref("");
const error = ref("");

async function load() {
  error.value = "";
  try {
    paths.value = await invoke("app_paths");
    agents.value = await invoke("list_agents");
    const v = Number(localStorage.getItem("coloop.askTimeout") || 60);
    if (v >= 10 && v <= 600) askTimeout.value = v;
  } catch (e) {
    error.value = String(e);
  }
}

function saveTimeout() {
  const v = Math.min(600, Math.max(10, Number(askTimeout.value) || 60));
  askTimeout.value = v;
  try {
    localStorage.setItem("coloop.askTimeout", String(v));
  } catch (_) {}
  savedHint.value = `已保存：权限确认最多等待 ${v} 秒，超时自动拒绝`;
  setTimeout(() => (savedHint.value = ""), 2600);
}

onMounted(load);
</script>

<template>
  <div class="page set-page">
    <header class="page-head">
      <div>
        <h1>设置</h1>
        <p class="sub">本地数据位置、Agent 接入配置与默认行为</p>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <div class="group-label"><span>默认行为</span></div>
    <section class="panel set-panel">
      <div class="set-row">
        <div class="grow">
          <b>权限请求等待时间</b>
          <p class="desc">未命中预授权规则时，弹出确认等待人工应答的秒数；超时自动拒绝。范围 10–600 秒。</p>
        </div>
        <input v-model.number="askTimeout" class="input num" type="number" min="10" max="600" />
        <button class="btn btn-tonal btn-sm" @click="saveTimeout">保存</button>
      </div>
      <p v-if="savedHint" class="hint-ok">{{ savedHint }}</p>
    </section>

    <div class="group-label"><span>Agent 接入</span></div>
    <section class="panel set-panel">
      <div v-for="a in agents" :key="a.id" class="agent">
        <div class="row">
          <b>{{ a.display }}</b>
          <span class="pill" :class="a.exists ? 'ok' : 'bad'">{{ a.exists ? "已安装" : "未安装" }}</span>
          <span v-if="a.model" class="pill neutral mono">模型 {{ a.model }}</span>
        </div>
        <div class="kv"><span class="k">可执行</span><span class="v mono">{{ a.bin }}</span></div>
        <div class="kv"><span class="k">参数</span><span class="v mono">{{ a.args.join(" ") || "（无）" }}</span></div>
      </div>
    </section>

    <div class="group-label"><span>本地数据</span></div>
    <section v-if="paths" class="panel set-panel">
      <div class="kv"><span class="k">审计库</span><span class="v mono">{{ paths.audit_db }}</span></div>
      <div class="kv"><span class="k">自检记录</span><span class="v mono">{{ paths.checks_dir }}</span></div>
      <div class="kv"><span class="k">项目注册表</span><span class="v mono">{{ paths.projects_file }}</span></div>
      <div class="kv"><span class="k">任务 worktree</span><span class="v mono">{{ paths.worktrees_dir }}</span></div>
      <div class="kv"><span class="k">受管配置</span><span class="v mono">{{ paths.managed_dir }}</span></div>
    </section>

    <div class="group-label"><span>关于</span></div>
    <section class="panel set-panel about">
      <div><b>CoLoop</b><span class="tiny"> · Personal Edition · v0.1.0</span></div>
      <p class="desc">本地优先的个人多 Agent 协作桌面端。Tauri 2 + Vue 3 + Rust，Agent 走 ACP v1，任务按分支隔离，数据只留在本机。</p>
    </section>
  </div>
</template>

<style scoped>
.set-page {
  max-width: 860px;
}

.group-label {
  display: flex;
  align-items: center;
  margin: 22px 2px 9px;
  font-size: 12px;
  font-weight: 600;
  color: var(--text-2);
}

.set-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.set-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.set-row b,
.agent b {
  font-size: 13px;
  font-weight: 600;
}

.desc {
  margin: 3px 0 0;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-2);
}

.num {
  width: 84px;
  flex: none;
  text-align: right;
}

.hint-ok {
  margin: 0;
  padding: 8px 10px;
  border-radius: 9px;
  background: var(--ok-soft);
  color: var(--ok);
  font-size: 12px;
}

.agent {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 10px 12px;
  border-radius: 11px;
  background: var(--bg);
}

.kv {
  display: grid;
  grid-template-columns: 78px 1fr;
  gap: 10px;
  font-size: 12px;
}

.kv .k {
  color: var(--text-2);
}

.kv .v {
  color: var(--text);
  word-break: break-all;
  user-select: text;
}

.about .desc {
  margin-top: 0;
}
</style>
