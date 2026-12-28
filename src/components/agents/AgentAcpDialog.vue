<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import { AGENTS_CTX } from "./agentsContext.js";

const ctx = inject(AGENTS_CTX);
const {
  acpDialog,
  acpSaving,
  acpCatalog,
  applyPreset,
  browseAcpBin,
  saveAcp,
  deleteAcp,
} = ctx;
</script>
<template>

      <AppDialog
        :open="!!acpDialog"
        dismissible
        max-width="620px"
        @close="acpDialog = null"
      >
        <template #header>
          <div class="dlg-title">{{ acpDialog?.editing ? "编辑自定义 ACP" : "添加自定义 ACP" }}</div>
          <div class="dlg-sub">登记本机已安装的 ACP CLI；CoLoop 不代为下载或安装</div>
        </template>
        <div v-if="acpDialog" class="cfg-body">
          <p class="cfg-note">
            通用 ACP 使用协议级权限门禁与板块沙箱，不提供平台级防篡改；保存后需通过三项安全自检才能派发任务。
          </p>
          <label class="cfg-label">从内置目录填入启动参数（可选）</label>
          <div class="preset-list">
            <m3e-button
              v-for="c in acpCatalog.filter((x) => x.source === 'builtin')"
              :key="c.id"
              variant="tonal"
              size="extra-small"
              @click="applyPreset(c)"
            >
              {{ c.display }}
            </m3e-button>
          </div>

          <label class="cfg-label" for="acp-id">ID（小写字母 / 数字 / 连字符）</label>
          <m3e-text-field
            id="acp-id"
            label="ID"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :disabled="acpDialog.editing"
            :value="acpDialog.id"
            placeholder="my-acp"
            @input="acpDialog.id = $event.target.value.toLowerCase()"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-display">显示名称</label>
          <m3e-text-field
            id="acp-display"
            label="显示名称"
            hide-label
            variant="filled"
            autocomplete="off"
            :value="acpDialog.display"
            placeholder="My ACP"
            @input="acpDialog.display = $event.target.value"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-bin">可执行文件路径</label>
          <div class="cfg-row">
            <m3e-text-field
              id="acp-bin"
              class="grow"
              label="可执行文件路径"
              hide-label
              variant="filled"
              autocomplete="off"
              spellcheck="false"
              :value="acpDialog.bin"
              placeholder="C:/path/to/agent-acp.exe"
              @input="acpDialog.bin = $event.target.value"
            ></m3e-text-field>
            <m3e-button variant="tonal" size="small" @click="browseAcpBin">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
              浏览
            </m3e-button>
          </div>

          <label class="cfg-label" for="acp-args">启动参数（空格分隔）</label>
          <m3e-text-field
            id="acp-args"
            label="启动参数"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :value="acpDialog.argsText"
            placeholder="acp"
            @input="acpDialog.argsText = $event.target.value"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-login">登录命令（可选）</label>
          <m3e-text-field
            id="acp-login"
            label="登录命令"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :value="acpDialog.login_command"
            placeholder="agent login"
            @input="acpDialog.login_command = $event.target.value"
          ></m3e-text-field>

          <label class="cfg-label" for="acp-hint">登录提示（可选）</label>
          <m3e-text-field
            id="acp-hint"
            label="登录提示"
            hide-label
            variant="filled"
            autocomplete="off"
            :value="acpDialog.login_hint"
            placeholder="在终端完成登录后重试"
            @input="acpDialog.login_hint = $event.target.value"
          ></m3e-text-field>
        </div>
        <template #actions>
          <m3e-button v-if="acpDialog?.editing" variant="text" :disabled="acpSaving" @click="deleteAcp">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
            删除
          </m3e-button>
          <span class="grow"></span>
          <m3e-button variant="text" :disabled="acpSaving" @click="acpDialog = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="acpSaving" @click="saveAcp">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
            {{ acpSaving ? "保存中…" : "保存" }}
          </m3e-button>
        </template>
      </AppDialog>
</template>

<style scoped src="./AgentAcpDialog.css"></style>
