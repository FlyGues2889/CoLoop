<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import MarkdownView from "../MarkdownView.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  copyReplyText,
  fullTime,
  replyHistoryEntry,
  replyHistoryOpen,
  replyHistoryTab,
  selReplyEntries,
} = ctx;
</script>

<template>
<!-- 全部消息：按轮次从新到旧分 Tab 展示 -->
<AppDialog :open="replyHistoryOpen" dismissible width="680px" max-height="640px" aria-label="全部消息"
  @close="replyHistoryOpen = false">
  <template #header>
    <div class="dlg-title">全部消息</div>
    <div class="dlg-sub">共 {{ selReplyEntries.length }} 轮 · 从新到旧</div>
  </template>
  <div v-if="replyHistoryEntry" class="reply-history-body">
    <m3e-tabs class="reply-history-tabs density-3" variant="primary" aria-label="回复轮次">
      <m3e-tab v-for="(r, i) in selReplyEntries" :key="`rh-tab-${i}`" :selected="replyHistoryTab === i"
        @click="replyHistoryTab = i">
        第 {{ selReplyEntries.length - i }} 轮
      </m3e-tab>
    </m3e-tabs>
    <div class="reply-history-meta">
      <span class="tiny">{{ replyHistoryEntry.ts ? fullTime(replyHistoryEntry.ts) : "" }}</span>
      <span class="grow"></span>
      <m3e-icon-button variant="standard" size="extra-small" aria-label="复制这一轮"
        @click="copyReplyText(replyHistoryEntry.text)">
        <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
      </m3e-icon-button>
    </div>
    <div class="reply-history-content">
      <MarkdownView class="answer big" :source="replyHistoryEntry.text" />
    </div>
  </div>
  <template #actions>
    <m3e-button variant="text" @click="replyHistoryOpen = false">关闭</m3e-button>
  </template>
</AppDialog>
</template>

<style scoped>
.reply-history-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
}

.reply-history-tabs {
  flex: none;
  --m3e-tabs-container-color: transparent;
}

.reply-history-tabs.density-3 {
  --md-sys-density-scale: -3;
}

.reply-history-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}

.reply-history-content {
  min-width: 0;
  padding: 1px 2px;
}
</style>
