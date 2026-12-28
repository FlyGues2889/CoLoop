<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import { AGENTS_CTX } from "./agentsContext.js";

const ctx = inject(AGENTS_CTX);
const {
  configTarget,
  cfgBin,
  cfgArgs,
  cfgSaving,
  browseCli,
  saveConfig,
  SOURCE_LABEL,
} = ctx;
</script>
<template>

      <AppDialog
        :open="!!configTarget"
        dismissible
        max-width="560px"
        @close="configTarget = null"
      >
        <template #header>
          <div class="dlg-title">指定 CLI</div>
          <div class="dlg-sub">{{ configTarget?.display }}</div>
        </template>
        <div v-if="configTarget" class="cfg-body">
          <p class="cfg-note">
            默认路径不可用时可在此指定其他可执行文件；保存后需重新自检。
          </p>
          <label class="cfg-label" for="cli-bin">可执行文件</label>
          <div class="cfg-row">
            <m3e-text-field
              id="cli-bin"
              class="grow"
              label="可执行文件路径"
              hide-label
              variant="filled"
              autocomplete="off"
              spellcheck="false"
              :value="cfgBin"
              :placeholder="configTarget.default_bin"
              @input="cfgBin = $event.target.value"
            ></m3e-text-field>
            <m3e-button variant="tonal" size="small" @click="browseCli">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
              浏览
            </m3e-button>
          </div>
          <p class="cfg-hint">留空并保存可恢复自动检测（默认：<span class="mono">{{ configTarget.default_bin }}</span>）</p>

          <label class="cfg-label" for="cli-args">启动参数（空格分隔）</label>
          <m3e-text-field
            id="cli-args"
            label="启动参数"
            hide-label
            variant="filled"
            autocomplete="off"
            spellcheck="false"
            :value="cfgArgs"
            :placeholder="configTarget.default_args.join(' ') || '无需参数'"
            @input="cfgArgs = $event.target.value"
          ></m3e-text-field>
          <p class="cfg-hint">
            当前来源：{{ SOURCE_LABEL[configTarget.source] || configTarget.source }} · 生效参数：
            <span class="mono">{{ configTarget.args.join(" ") || "（无）" }}</span>
          </p>
        </div>
        <template #actions>
          <m3e-button variant="text" :disabled="cfgSaving" @click="saveConfig(true)">恢复自动检测</m3e-button>
          <span class="grow"></span>
          <m3e-button variant="text" :disabled="cfgSaving" @click="configTarget = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="cfgSaving" @click="saveConfig(false)">
            {{ cfgSaving ? "保存中…" : "保存" }}
          </m3e-button>
        </template>
      </AppDialog>
</template>

<style scoped src="./AgentConfigDialog.css"></style>
