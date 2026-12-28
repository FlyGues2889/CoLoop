<script setup>
import { inject, ref, watch, onBeforeUnmount, nextTick, onMounted } from "vue";
import AppDialog from "../AppDialog.vue";
import { TASK_PAGE } from "./taskContext.js";

const props = defineProps({ open: { type: Boolean, default: false } });
const emit = defineEmits(["close"]);

const ctx = inject(TASK_PAGE);
const {
  terminalId,
  terminalAlive,
  terminalCwd,
  terminalShell,
  attachTerminal,
  openTerminal,
  closeTerminal,
  registerSink,
  writeTerminal,
  resizeTerminal,
} = ctx;

const termEl = ref(null);
let term = null;
let fit = null;
let termMod = null;
let fitMod = null;
let unregisterSink = null;
let resizeObserver = null;

function syncSize() {
  if (!term || !terminalId.value) return;
  resizeTerminal(term.cols, term.rows);
}

async function ensureTerminal() {
  if (!term && termEl.value) {
    /* xterm 体积较大：打开终端抽屉时才动态拉取终端与适配插件及其样式 */
    const [termModule, fitModule, cssModule] = await Promise.all([
      import("@xterm/xterm"),
      import("@xterm/addon-fit"),
      import("@xterm/xterm/css/xterm.css"),
    ]);
    termMod = termModule;
    fitMod = fitModule;
    /* 动态导入期间抽屉可能已被关闭：宿主元素卸载就不再创建终端 */
    if (!termEl.value) return;
    term = new termMod.Terminal({
      fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
      fontSize: 12,
      convertEol: true,
      scrollback: 5000,
    });
    fit = new fitMod.FitAddon();
    term.loadAddon(fit);
    term.open(termEl.value);
    term.onData((data) => writeTerminal(data));
    unregisterSink = registerSink((text) => term.write(text));
    resizeObserver = new ResizeObserver(() => {
      fit?.fit();
      syncSize();
    });
    resizeObserver.observe(termEl.value);
  }
  if (!terminalId.value) {
    await attachTerminal();
    if (!terminalId.value) await openTerminal();
  }
  await nextTick();
  fit?.fit();
  syncSize();
  term?.focus();
}

watch(
  () => props.open,
  async (open) => {
    if (open) await ensureTerminal();
  }
);

onMounted(() => {
  if (props.open) ensureTerminal();
});

onBeforeUnmount(() => {
  unregisterSink?.();
  resizeObserver?.disconnect();
  term?.dispose();
  term = null;
});

function hide() {
  emit("close");
}

async function killSession() {
  await closeTerminal();
  term?.clear();
}
</script>

<template>
  <AppDialog :open="open" dismissible height="60vh" max-width="760px" @close="hide">
    <template #header>
      <div class="dlg-title">终端</div>
      <div class="dlg-sub">
        在任务工作目录内执行命令；会话不经过 Agent 权限策略与审计
        <span v-if="terminalShell || terminalCwd" class="term-meta mono">
          · {{ terminalShell }} · {{ terminalCwd }}
        </span>
      </div>
    </template>

    <div class="term-wrap">
      <div ref="termEl" class="term-host"></div>
      <div v-if="!terminalAlive" class="term-hint tiny">会话已结束</div>
    </div>

    <template #actions>
      <m3e-button variant="text" @click="killSession">结束会话</m3e-button>
      <m3e-button variant="tonal" @click="hide">关闭</m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.term-wrap {
  position: relative;
  height: var(--app-dialog-content-height, 420px);
  min-height: 0;
  border-radius: var(--r-sm);
  background: #0f1115;
  overflow: hidden;
}

.term-host {
  height: 100%;
  padding: 6px;
}

.term-meta {
  opacity: 0.75;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.term-hint {
  position: absolute;
  inset: auto 0 8px;
  text-align: center;
  color: var(--on-surface-variant);
}
</style>
