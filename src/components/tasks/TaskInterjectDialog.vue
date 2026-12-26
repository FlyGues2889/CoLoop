<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import { TASK_PAGE } from "./taskContext.js";

const ctx = inject(TASK_PAGE);
const {
  closeInterject,
  confirmInterject,
  interjectNote,
  interjectTarget,
  sendingInterject,
  taskTitle,
} = ctx;
</script>

<template>
<!-- 执行中插话：复用继续会话窗口样式，只保留补充信息 -->
<AppDialog :open="!!interjectTarget" :dismissible="!sendingInterject" width="760px" max-height="760px"
  @close="closeInterject">
  <template #header>
    <div class="dlg-title">继续会话</div>
    <div class="dlg-sub">{{ interjectTarget ? taskTitle(interjectTarget) : "" }}</div>
  </template>
  <div v-if="interjectTarget" class="task-form resume-form">
    <m3e-list variant="segmented" class="form-list" aria-label="继续会话设置">
      <m3e-list-item class="form-item goal-item">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
        <h3 class="fl-title">补充信息</h3>
        <div slot="supporting-text" class="fl-body">
          <textarea class="form-ta" aria-label="补充信息" autocomplete="off" spellcheck="false"
            placeholder="输入要补充给当前会话的信息" :value="interjectNote" :disabled="sendingInterject"
            @input="interjectNote = $event.target.value"></textarea>
        </div>
      </m3e-list-item>
    </m3e-list>
  </div>
  <template #actions>
    <m3e-button variant="text" :disabled="sendingInterject" @click="closeInterject">
      <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
    </m3e-button>
    <m3e-button variant="filled" :disabled="sendingInterject || !interjectNote.trim()"
      @click="confirmInterject">
      <span class="material-symbols-rounded" slot="icon" :class="{ spin: sendingInterject }"
        aria-hidden="true">{{
          sendingInterject ? "progress_activity" : "send" }}</span>
      {{ sendingInterject ? "发送中…" : "发送插话" }}
    </m3e-button>
  </template>
</AppDialog>
</template>
