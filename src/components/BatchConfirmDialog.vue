<script setup>
import { ref, watch } from "vue";
import AppDialog from "./AppDialog.vue";

/* 批量操作确认弹窗：展示将执行 / 将跳过（附原因）/ 警告，固定高度、主体不滚动、清单区内部滚动。 */
const props = defineProps({
  open: { type: Boolean, default: false },
  plan: { type: Object, default: null },
});
const emit = defineEmits(["confirm", "cancel"]);

const skipOpen = ref(false);

watch(
  () => props.plan,
  () => { skipOpen.value = false; }
);

function onCancel() {
  emit("cancel");
}
</script>

<template>
  <AppDialog
    :open="open"
    :alert="!!plan?.danger"
    :dismissible="!plan?.danger"
    max-width="500px"
    height="480px"
    @close="onCancel"
  >
    <template #header>
      <div class="dlg-title">{{ plan?.title || "批量操作" }}</div>
      <div v-if="plan?.summary" class="dlg-sub">{{ plan.summary }}</div>
    </template>

    <div v-if="plan" class="batch-confirm">
      <p v-if="plan.desc" class="bc-desc" :class="{ danger: plan.danger }">{{ plan.desc }}</p>
      <div v-for="(w, i) in plan.warnings || []" :key="i" class="bc-warn">
        <span class="material-symbols-rounded bc-warn-ic" aria-hidden="true">warning</span>
        <span>{{ w }}</span>
      </div>

      <div v-if="plan.runnable?.length" class="bc-section">
        <div class="bc-sec-head">将执行 {{ plan.runnable.length }} 个</div>
        <div class="bc-list">
          <div v-for="r in plan.runnable" :key="r.task.id" class="bc-row">
            <span class="material-symbols-rounded bc-row-ic" aria-hidden="true">{{ plan.icon || "check_circle" }}</span>
            <span class="bc-row-main">
              <span class="bc-row-title">{{ r.task.title || r.task.id }}</span>
              <span v-if="r.hint" class="bc-row-meta">{{ r.hint }}</span>
            </span>
          </div>
        </div>
      </div>

      <div v-if="plan.skipped?.length" class="bc-skip">
        <button type="button" class="bc-skip-toggle" @click="skipOpen = !skipOpen">
          <span class="material-symbols-rounded bc-skip-ic" aria-hidden="true">skip_next</span>
          <span>将跳过 {{ plan.skipped.length }} 个</span>
          <span class="bc-skip-arrow material-symbols-rounded" :class="{ open: skipOpen }" aria-hidden="true">expand_more</span>
        </button>
        <div v-if="skipOpen" class="bc-list bc-list-skip">
          <div v-for="s in plan.skipped" :key="s.task.id" class="bc-row bc-row-skip">
            <span class="bc-row-main">
              <span class="bc-row-title">{{ s.task.title || s.task.id }}</span>
              <span class="bc-row-reason">{{ s.reason }}</span>
            </span>
          </div>
        </div>
      </div>
    </div>

    <template #actions>
      <m3e-button variant="text" @click="onCancel">
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">close</span>
        取消
      </m3e-button>
      <m3e-button
        variant="filled"
        :disabled="!plan?.runnable?.length"
        :class="{ 'bc-danger-btn': !!plan?.danger }"
        @click="emit('confirm')"
      >
        <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ plan?.icon || "check" }}</span>
        {{ plan?.confirmLabel || "确认" }}
      </m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.batch-confirm {
  display: flex;
  flex-direction: column;
  gap: 10px;
  height: 100%;
  min-height: 0;
  overflow: hidden;
}
.bc-desc {
  margin: 0;
  font-size: 13px;
  line-height: 19px;
  color: var(--on-surface-variant);
}
.bc-desc.danger {
  color: var(--error);
}
.bc-warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: 10px;
  background: color-mix(in srgb, var(--tertiary-container) 70%, transparent);
  color: var(--on-tertiary-container);
  font-size: 12.5px;
  line-height: 18px;
  flex: none;
}
.bc-warn-ic {
  font-size: 18px;
  line-height: 18px;
  flex: none;
}
.bc-section {
  display: flex;
  flex-direction: column;
  min-height: 0;
  flex: 1 1 auto;
  gap: 6px;
}
.bc-sec-head {
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
  flex: none;
}
.bc-list {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  border-radius: 12px;
  background: var(--surface-container);
  padding: 4px 0;
}
.bc-row {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 6px 12px;
}
.bc-row-ic {
  font-size: 18px;
  line-height: 20px;
  color: var(--primary);
  flex: none;
}
.bc-row-main {
  display: flex;
  flex-direction: column;
  min-width: 0;
  gap: 1px;
}
.bc-row-title {
  font-size: 13px;
  line-height: 19px;
  color: var(--on-surface);
  overflow-wrap: anywhere;
}
.bc-row-meta {
  font-size: 11.5px;
  line-height: 16px;
  color: var(--on-surface-variant);
}
.bc-row-reason {
  font-size: 11.5px;
  line-height: 16px;
  color: var(--error);
  overflow-wrap: anywhere;
}
.bc-skip {
  display: flex;
  flex-direction: column;
  gap: 6px;
  flex: 0 1 auto;
  min-height: 0;
  max-height: 40%;
}
.bc-skip-toggle {
  display: flex;
  align-items: center;
  gap: 6px;
  border: 0;
  background: transparent;
  padding: 4px 2px;
  border-radius: 8px;
  color: var(--on-surface-variant);
  font-size: 12px;
  font-weight: 600;
  cursor: pointer;
  flex: none;
}
.bc-skip-toggle:hover {
  background: var(--surface-container-high);
}
.bc-skip-ic {
  font-size: 18px;
  line-height: 18px;
}
.bc-skip-arrow {
  font-size: 18px;
  line-height: 18px;
  transition: transform 0.18s ease;
  margin-left: auto;
}
.bc-skip-arrow.open {
  transform: rotate(180deg);
}
.bc-list-skip {
  flex: 1 1 auto;
  background: color-mix(in srgb, var(--surface-container) 70%, transparent);
}
.bc-danger-btn {
  --m3e-filled-button-container-color: var(--error);
  --m3e-filled-button-label-text-color: var(--on-error, #fff);
  --m3e-button-container-color: var(--error);
  --m3e-button-label-text-color: var(--on-error, #fff);
}
</style>