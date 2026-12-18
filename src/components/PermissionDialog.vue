<script setup>
import { onMounted, onUnmounted } from "vue";

const props = defineProps({
  req: { type: Object, required: true },
});
const emit = defineEmits(["answer"]);

const kindLabels = {
  read: "读取",
  edit: "写入",
  execute: "命令",
  fetch: "网络",
  other: "操作",
};

function onKey(e) {
  if (e.key === "Escape") emit("answer", false);
}

onMounted(() => window.addEventListener("keydown", onKey));
onUnmounted(() => window.removeEventListener("keydown", onKey));
</script>

<template>
  <div class="overlay" @click.self="emit('answer', false)">
    <div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="perm-title">
      <h2 id="perm-title">权限请求</h2>
      <p class="sub">{{ req.tool || req.kind }} · {{ kindLabels[req.kind] || req.kind }}</p>

      <div class="detail">
        <div v-if="req.title" class="line">
          <span class="k">操作</span>
          <span class="v">{{ req.title }}</span>
        </div>
        <div v-if="req.paths && req.paths.length" class="line">
          <span class="k">路径</span>
          <span class="v mono">{{ req.paths.join("\n") }}</span>
        </div>
        <div v-if="req.command" class="line">
          <span class="k">命令</span>
          <span class="v mono">{{ req.command }}</span>
        </div>
      </div>

      <p class="note">{{ req.timeoutSecs }} 秒后自动拒绝</p>

      <div class="actions">
        <button class="btn btn-ghost" @click="emit('answer', false)">
          <span class="msr" aria-hidden="true">close</span>拒绝
        </button>
        <button class="btn btn-primary" @click="emit('answer', true)">
          <span class="msr" aria-hidden="true">check</span>允许一次
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.overlay {
  position: fixed;
  inset: 0;
  z-index: 50;
  display: flex;
  align-items: center;
  justify-content: center;
  background: var(--scrim-color);
}

.dialog {
  width: 440px;
  max-width: calc(100vw - 48px);
  background: var(--surface-container-high);
  border-radius: var(--r-2xl);
  padding: 24px 24px 20px;
  box-shadow: var(--elevation-3);
  animation: dlg-in var(--dur-spatial-fast) var(--ease-spatial-fast) both;
}

@keyframes dlg-in {
  from {
    opacity: 0;
    transform: scale(0.92);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

h2 {
  margin: 0;
  font-size: 22px;
  line-height: 28px;
  font-weight: 500;
}

.sub {
  margin: 6px 0 0;
  font-size: 13px;
  color: var(--on-surface-variant);
}

.detail {
  margin-top: 16px;
  padding: 14px 16px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  display: flex;
  flex-direction: column;
  gap: 10px;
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
  font-weight: 600;
  color: var(--on-surface-variant);
}

.v {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}

.note {
  margin: 12px 2px 0;
  font-size: 12px;
  color: var(--on-surface-variant);
}

.actions {
  margin-top: 18px;
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
