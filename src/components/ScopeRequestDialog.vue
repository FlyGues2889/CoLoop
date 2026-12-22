<script setup>
/* 申请额外修改范围：AI 在任务执行或继续会话中通过内置工具申请修改当前范围外的路径。
   批准后这些路径加入本任务的允许修改范围（含后续继续会话），后续同类修改不再被范围拦截。 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import AppDialog from "./AppDialog.vue";

const props = defineProps({
  req: { type: Object, required: true },
});
const emit = defineEmits(["answer"]);

const left = ref(Math.max(1, Number(props.req.timeoutSecs) || 120));
let timer = null;
let settled = false;

function finish(allow) {
  if (settled) return;
  settled = true;
  if (timer) clearInterval(timer);
  emit("answer", allow);
}

onMounted(() => {
  timer = setInterval(() => {
    left.value -= 1;
    if (left.value <= 0) finish(false);
  }, 1000);
});
onUnmounted(() => {
  if (timer) clearInterval(timer);
});

const paths = computed(() => props.req.paths || []);
const currentScopes = computed(() => props.req.currentScopes || []);

function iconOf(p) {
  const last = String(p || "").split("/").pop() || "";
  return last.includes(".") ? "description" : "folder_open";
}
</script>

<template>
  <AppDialog open alert min-width="480px" @close="finish(false)">
    <template #header>
      <span class="dlg-title">申请额外修改范围</span>
      <span class="dlg-sub">
        {{ `${req.taskTitle || req.taskId || "当前任务"} · ${left} 秒后自动拒绝` }}
      </span>
    </template>

    <div class="detail">
      <div class="warn">
        <span class="material-symbols-rounded-fill" aria-hidden="true">shield</span>
        <span>AI 申请在本任务中额外修改以下路径。批准后这些路径会加入当前任务的允许修改范围（后续继续会话同样有效），仍受项目安全策略约束。</span>
      </div>
      <div v-if="req.reason" class="line">
        <span class="k">原因</span>
        <span class="v">{{ req.reason }}</span>
      </div>
      <div class="line">
        <span class="k">路径</span>
        <ul class="paths">
          <li v-for="p in paths" :key="p" class="mono">
            <span class="material-symbols-rounded" aria-hidden="true">{{ iconOf(p) }}</span>
            <span>{{ p }}</span>
          </li>
        </ul>
      </div>
      <div v-if="currentScopes.length" class="line">
        <span class="k">当前</span>
        <span class="v muted">{{ currentScopes.join("、") }}</span>
      </div>
      <div v-if="req.rejected && req.rejected.length" class="line">
        <span class="k">忽略</span>
        <span class="v muted">{{ req.rejected.join("；") }}</span>
      </div>
    </div>

    <template #actions>
      <m3e-button variant="text" @click="finish(false)">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">close</span>
        拒绝
      </m3e-button>
      <m3e-button variant="filled" @click="finish(true)">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">verified_user</span>
        允许修改
      </m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.detail {
  padding: 14px 16px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}

.warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--primary-container);
  color: var(--on-primary-container);
  font-size: 12px;
  line-height: 16px;
}

.warn .material-symbols-rounded-fill {
  font-size: 16px;
  margin-top: 2px;
  flex: none;
}

.line {
  display: flex;
  gap: 12px;
  align-items: baseline;
}

.k {
  flex: none;
  width: 32px;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  color: var(--on-surface-variant);
}

.v {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}

.v.muted {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.paths {
  flex: 1;
  min-width: 0;
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 160px;
  overflow: auto;
}

.paths li {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  border-radius: var(--r-sm);
  background: var(--surface-container-low);
  font-size: 13px;
  line-height: 18px;
  user-select: text;
}

.paths li .material-symbols-rounded {
  font-size: 16px;
  color: var(--primary);
  flex: none;
}

.paths li span:last-child {
  min-width: 0;
  overflow-wrap: anywhere;
  word-break: break-all;
}
</style>