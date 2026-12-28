<script setup>
import { computed, ref, watch, inject } from "vue";
import { invoke } from "../../lib/tauri.js";
import { TASK_PAGE } from "./taskContext.js";

/* 任务详情「上下文」小节：最近一次派发注入的上下文清单（任务书 / 契约条款 / 知识命中 /
   记忆命中 / 引用回复 / 上轮回复 / MCP / Skill），只读回溯。 */
const props = defineProps({
  root: { type: String, default: "" },
  task: { type: Object, required: true },
});

const ctx = inject(TASK_PAGE, null);
const ago = ctx?.ago || (() => "");
const fullTime = ctx?.fullTime || (() => "");

const manifest = ref(null);
const loading = ref(false);
const error = ref("");

const MODE_LABELS = {
  dispatch: "派发",
  resume: "继续会话",
  redispatch: "重新派发",
  relay: "接力",
  collab_candidate: "候选对比",
};
const TYPE_LABELS = {
  task_brief: "任务书",
  contract_clause: "契约条款",
  knowledge_hit: "知识命中",
  memory_hit: "记忆命中",
  ref_reply: "引用任务回复",
  prev_reply: "上轮回复",
  mcp: "MCP 工具",
  skill: "Skill",
};

const items = computed(() => manifest.value?.items || []);
const modeLabel = computed(() => MODE_LABELS[manifest.value?.mode] || manifest.value?.mode || "");
const totalChars = computed(() => Number(manifest.value?.totalChars || 0));
const timeText = computed(() => ago(manifest.value?.ts));
const timeTitle = computed(() => fullTime(manifest.value?.ts));

function typeLabel(t) {
  return TYPE_LABELS[t] || t || "上下文";
}

async function load() {
  const id = props.task?.id;
  if (!props.root || !id) {
    manifest.value = null;
    return;
  }
  loading.value = true;
  error.value = "";
  try {
    const res = await invoke("task_context_manifest", { root: props.root, id });
    manifest.value = res || null;
  } catch (e) {
    error.value = String(e?.message || e || "读取上下文清单失败");
    manifest.value = null;
  } finally {
    loading.value = false;
  }
}

watch(
  () => [props.root, props.task?.id, props.task?.updated_at, props.task?.status],
  () => void load(),
  { immediate: true }
);

/* 每次派发 / 继续 / 重新派发后由父级调用刷新 */
function refresh() {
  void load();
}

defineExpose({ refresh });
</script>

<template>
  <m3e-list v-if="manifest || loading || error" variant="segmented" class="manifest-list" aria-label="上下文清单">
    <m3e-list-item>
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">context</span>
      上下文清单
      <span v-if="manifest" slot="trailing" class="tiny quiet manifest-time" :title="timeTitle">
        {{ timeText }} · {{ modeLabel }} · {{ totalChars }} 字
      </span>
      <div v-if="loading || error || !items.length" slot="supporting-text" class="tab-block">
        <p v-if="loading" class="tiny quiet">读取上下文清单…</p>
        <p v-else-if="error" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ error }}</span>
        </p>
        <p v-else class="tiny quiet">最近一次派发没有记录注入的上下文。</p>
      </div>
    </m3e-list-item>
    <m3e-list-item v-for="(it, i) in items" :key="i">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">description</span>
      <h3 class="fl-title">{{ typeLabel(it.type) }}</h3>
      <span slot="trailing" class="tiny quiet mono">{{ it.chars }} 字</span>
      <div slot="supporting-text" class="fl-body manifest-body">
        <span class="tiny quiet manifest-source" :title="it.source">{{ it.source || "—" }}</span>
        <span class="manifest-summary">{{ it.summary || "" }}</span>
      </div>
    </m3e-list-item>
  </m3e-list>
</template>

<style scoped>
.manifest-list {
  margin-top: 12px;
}

.manifest-time {
  max-width: 52%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.manifest-body {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.manifest-source {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.manifest-summary {
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
}
</style>
