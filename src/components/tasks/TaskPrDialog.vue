<script setup>
import { inject, computed } from "vue";
import AppDialog from "../AppDialog.vue";
import { TASK_PAGE } from "./taskContext.js";

const emit = defineEmits(["close"]);

const ctx = inject(TASK_PAGE);
const {
  prOpen,
  prBusy,
  prError,
  pr,
  prTitle,
  prBody,
  prUrl,
  pushOpen,
  createGh,
} = ctx;

function copyUrl() {
  if (!prUrl.value) return;
  navigator.clipboard?.writeText(prUrl.value).catch(() => { });
}

const dialogOpen = computed({
  get: () => prOpen.value,
  set: (v) => {
    if (!v) emit("close");
  },
});

const hostLabel = computed(() => {
  const h = pr.value?.host;
  return h === "github" ? "GitHub" : h === "gitlab" ? "GitLab" : "其他平台";
});

const canGh = computed(() => !!pr.value?.ghAvailable && pr.value?.host === "github");
</script>

<template>
  <AppDialog :open="dialogOpen" dismissible max-width="600px" @close="emit('close')">
    <template #header>
      <div class="dlg-title">创建 PR / MR</div>
      <div class="dlg-sub" v-if="pr">
        <span class="mono">{{ pr.branch }}</span> → <span class="mono">{{ pr.base }}</span>
        <span v-if="pr.remote" class="tiny"> · 远端 {{ pr.remote }}（{{ hostLabel }}）</span>
        <span v-if="pr.ahead" class="tiny"> · 领先 {{ pr.ahead }} 个提交</span>
      </div>
    </template>

    <div v-if="pr && !pr.supported" class="pr-warn">
      <span class="material-symbols-rounded" aria-hidden="true">warning</span>
      <span>没有可推送的远端仓库，或当前分支就是主分支，暂不支持创建 PR。</span>
    </div>

    <div class="pr-form">
      <label class="pr-field">
        <span class="tiny">标题</span>
        <input v-model="prTitle" class="pr-input" type="text" :disabled="!pr?.supported" />
      </label>
      <label class="pr-field">
        <span class="tiny">正文</span>
        <textarea v-model="prBody" class="pr-input pr-body" rows="10" :disabled="!pr?.supported" />
      </label>
      <p v-if="prError" class="pr-error tiny">{{ prError }}</p>

      <div v-if="prUrl" class="pr-url">
        <span class="material-symbols-rounded" aria-hidden="true">link</span>
        <a class="mono" :href="prUrl" @click.prevent="copyUrl">{{ prUrl }}</a>
        <m3e-button variant="text" size="extra-small" @click="copyUrl">复制链接</m3e-button>
      </div>
    </div>

    <template #actions>
      <m3e-button variant="text" @click="emit('close')">取消</m3e-button>
      <m3e-button
        v-if="canGh"
        variant="tonal"
        :disabled="prBusy || !pr?.supported"
        @click="createGh"
      >
        <span v-if="prBusy" class="material-symbols-rounded spin" slot="icon" aria-hidden="true">progress_activity</span>
        gh 直接创建
      </m3e-button>
      <m3e-button
        variant="filled"
        :disabled="prBusy || !pr?.supported"
        @click="pushOpen"
      >
        <span v-if="prBusy" class="material-symbols-rounded spin" slot="icon" aria-hidden="true">progress_activity</span>
        推送并打开创建页
      </m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.pr-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.pr-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.pr-field > span {
  color: var(--on-surface-variant);
}

.pr-input {
  border: 1px solid var(--outline-variant);
  border-radius: var(--r-sm);
  background: var(--surface-container-low);
  padding: 8px 10px;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface);
  font-family: inherit;
}

.pr-body {
  resize: vertical;
  font-family: var(--mono, ui-monospace, monospace);
  font-size: 12px;
}

.pr-warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-bottom: 12px;
  padding: 10px 12px;
  border-radius: var(--r-sm);
  background: var(--error-container);
  color: var(--on-error-container);
  font-size: 13px;
}

.pr-warn .material-symbols-rounded {
  flex: none;
  font-size: 18px;
}

.pr-error {
  color: var(--error);
}

.pr-url {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 12px;
  border-radius: var(--r-sm);
  background: var(--surface-container-high);
  font-size: 12px;
}

.pr-url a {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--primary);
  cursor: pointer;
}

.pr-url .material-symbols-rounded {
  flex: none;
  font-size: 16px;
}

.spin {
  animation: pr-spin 0.9s linear infinite;
}

@keyframes pr-spin {
  to { transform: rotate(360deg); }
}
</style>
