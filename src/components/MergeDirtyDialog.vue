<script setup>
import { ref, watch } from "vue";
import AppDialog from "./AppDialog.vue";

/* 合并前发现主工作区脏改动与分支改动重叠：不丢弃改动，只给暂存 / 提交 / 取消三种处理方式 */
const props = defineProps({
  open: { type: Boolean, default: false },
  branch: { type: String, default: "" },
  overlap: { type: Array, default: () => [] },
  otherDirty: { type: Array, default: () => [] },
  busy: { type: Boolean, default: false },
});

const emit = defineEmits(["cancel", "confirm"]);

const action = ref("stash");
const commitMessage = ref("");

function reset() {
  action.value = "stash";
  commitMessage.value = props.branch ? `保存本地改动，准备合并 ${props.branch}` : "保存本地改动";
}

watch(
  () => props.open,
  (on) => {
    if (on) reset();
  },
  { immediate: true }
);

function confirm() {
  if (props.busy) return;
  if (action.value === "commit" && !commitMessage.value.trim()) return;
  emit("confirm", {
    dirty_action: action.value,
    commit_message: action.value === "commit" ? commitMessage.value.trim() : null,
  });
}
</script>

<template>
  <AppDialog
    :open="open"
    dismissible
    max-width="520px"
    @close="emit('cancel')"
  >
    <template #header>
      <div class="dlg-title">主工作区有未提交改动</div>
      <div class="dlg-sub mono">{{ branch }}</div>
    </template>

    <div class="md-body">
      <p class="md-lead">以下文件与分支改动重叠，直接合并会覆盖本地修改，需要先处理：</p>
      <ul class="md-files">
        <li v-for="f in overlap" :key="f" class="mono">{{ f }}</li>
      </ul>
      <p v-if="otherDirty.length" class="md-note">
        其他未提交改动不受影响（{{ otherDirty.length }} 个）：{{ otherDirty.slice(0, 4).join("、") }}<template v-if="otherDirty.length > 4"> 等</template>
      </p>

      <div class="md-options" role="radiogroup" aria-label="处理方式">
        <button
          type="button"
          class="md-option"
          role="radio"
          :aria-checked="action === 'stash'"
          :class="{ on: action === 'stash' }"
          @click="action = 'stash'"
        >
          <span class="material-symbols-rounded" aria-hidden="true">{{
            action === "stash" ? "radio_button_checked" : "radio_button_unchecked"
          }}</span>
          <span class="md-option-text">
            <b>暂存这些改动，合并后自动恢复</b>
            <span class="tiny">用 git stash 暂存，合并完成后恢复；恢复冲突时会保留在 stash@{0}，到主工作区手动解决</span>
          </span>
        </button>

        <button
          type="button"
          class="md-option"
          role="radio"
          :aria-checked="action === 'commit'"
          :class="{ on: action === 'commit' }"
          @click="action = 'commit'"
        >
          <span class="material-symbols-rounded" aria-hidden="true">{{
            action === "commit" ? "radio_button_checked" : "radio_button_unchecked"
          }}</span>
          <span class="md-option-text">
            <b>只提交这些文件，再合并</b>
            <span class="tiny">只把重叠文件提交到主分支，不代你提交其他未提交改动</span>
          </span>
        </button>

        <m3e-text-field
          v-if="action === 'commit'"
          label="提交说明"
          variant="filled"
          autocomplete="off"
          spellcheck="false"
          :value="commitMessage"
          placeholder="填写提交说明"
          @input="commitMessage = $event.target.value"
        ></m3e-text-field>
      </div>
    </div>

    <template #actions>
      <m3e-button variant="text" :disabled="busy" @click="emit('cancel')">取消合并</m3e-button>
      <m3e-button
        variant="filled"
        :disabled="busy || (action === 'commit' && !commitMessage.trim())"
        @click="confirm"
      >
        <span
          class="material-symbols-rounded"
          slot="icon"
          :class="{ spin: busy }"
          aria-hidden="true"
        >{{ busy ? "progress_activity" : action === "commit" ? "commit" : "inventory_2" }}</span>
        {{ busy ? "处理中…" : action === "commit" ? "提交并合并" : "暂存并合并" }}
      </m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.md-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}

.md-lead {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.md-files {
  margin: 0;
  padding: 8px 12px;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 140px;
  overflow: auto;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  font-size: 12px;
  line-height: 16px;
  user-select: text;
}

.md-files li {
  min-width: 0;
  overflow-wrap: anywhere;
  word-break: break-all;
}

.md-note {
  margin: 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  word-break: break-word;
}

.md-options {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 2px;
}

.md-option {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  width: 100%;
  padding: 10px 12px;
  border: 1px solid var(--outline-variant);
  border-radius: var(--r-md);
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
  font: inherit;
}

.md-option.on {
  border-color: var(--primary);
  background: var(--surface-container-low);
}

.md-option .material-symbols-rounded {
  flex: none;
  font-size: 20px;
  line-height: 24px;
  color: var(--on-surface-variant);
}

.md-option.on .material-symbols-rounded {
  color: var(--primary);
}

.md-option-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.md-option-text b {
  font-size: 14px;
  line-height: 20px;
  font-weight: 500;
}

.md-option-text .tiny {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.spin {
  animation: md-spin 0.9s linear infinite;
}

@keyframes md-spin {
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