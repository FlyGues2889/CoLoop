<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import { AGENTS_CTX } from "./agentsContext.js";

const ctx = inject(AGENTS_CTX);
const { resetTarget, resetting, LOGOUT_NOTE, doReset } = ctx;
</script>
<template>

      <AppDialog
        :open="!!resetTarget"
        dismissible
        max-width="520px"
        @close="resetTarget = null"
      >
        <template #header>
          <div class="dlg-title">重置 CLI</div>
          <div class="dlg-sub">{{ resetTarget?.display }}</div>
        </template>
        <div v-if="resetTarget" class="reset-body">
          <p class="cfg-note">将重置以下内容：</p>
          <ul class="reset-list">
            <li class="reset-logout">
              {{ LOGOUT_NOTE[resetTarget.id] || "登录由该 ACP CLI 自身管理，CoLoop 不代为退出，仅清除 CoLoop 侧状态" }}
            </li>
            <li>安全自检记录（重置后需重新自检才能派发）</li>
            <li>模型探测缓存</li>
            <li>临时自检工作区</li>
            <li>界面里自定义的 CLI 路径与参数{{ resetTarget.id === "workbuddy" ? "、应用写入的受管设置" : "" }}</li>
          </ul>
          <p class="cfg-note">
            <b>不会</b>删除项目文件、任务、知识或对话历史。{{
              resetTarget.id === "workbuddy"
                ? "WorkBuddy 登录由客户端管理，如需退出请在 WorkBuddy 客户端操作。"
                : "再次使用该 Agent 前需要重新登录并自检。"
            }}
          </p>
        </div>
        <template #actions>
          <m3e-button variant="text" :disabled="resetting" @click="resetTarget = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="resetting" @click="doReset">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">logout</span>
            {{
              resetting
                ? "重置中…"
                : resetTarget?.id === "workbuddy" || resetTarget?.managed === false
                  ? "确认重置"
                  : "退出登录并重置"
            }}
          </m3e-button>
        </template>
      </AppDialog>
</template>

<style scoped src="./AgentResetDialog.css"></style>
