<script setup>
import { onMounted, onUnmounted } from "vue";

const props = defineProps({
  req: { type: Object, required: true },
});
const emit = defineEmits(["answer"]);

const kindLabels = {
  read: "读取",
  edit: "写入",
  execute: "执行命令",
  fetch: "网络访问",
  other: "其他操作",
};

function onKey(e) {
  if (e.key === "Escape") emit("answer", false);
}

onMounted(() => window.addEventListener("keydown", onKey));
onUnmounted(() => window.removeEventListener("keydown", onKey));
</script>

<template>
  <div class="overlay" @click.self="emit('answer', false)">
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="perm-title">
      <h2 id="perm-title">权限请求</h2>
      <p class="sub">
        {{ req.tool || req.kind }} · {{ kindLabels[req.kind] || req.kind }}
      </p>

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

      <p class="note">{{ req.timeoutSecs }} 秒内未响应将自动拒绝。</p>

      <div class="actions">
        <button class="btn btn-tonal" @click="emit('answer', false)">拒绝</button>
        <button class="btn btn-primary" @click="emit('answer', true)">允许一次</button>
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
  background: rgba(0, 0, 0, 0.28);
  backdrop-filter: blur(3px);
  -webkit-backdrop-filter: blur(3px);
}

.dialog {
  width: 420px;
  max-width: calc(100vw - 48px);
  background: var(--bg);
  border-radius: 18px;
  padding: 22px 24px 20px;
  box-shadow: var(--shadow);
}

h2 {
  margin: 0;
  font-size: 17px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.sub {
  margin: 4px 0 0;
  font-size: 12.5px;
  color: var(--text-2);
}

.detail {
  margin-top: 16px;
  background: var(--surface);
  border-radius: 12px;
  padding: 12px 14px;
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
  width: 30px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--text-2);
}

.v {
  flex: 1;
  min-width: 0;
  font-size: 12.5px;
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}

.note {
  margin: 12px 2px 0;
  font-size: 11.5px;
  color: var(--text-2);
}

.actions {
  margin-top: 16px;
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
