<script setup>
import { ref } from "vue";
import { exportDiagnostics } from "../composables/useDiagnostics.js";

/* 连接失败 / 连接中页面的「导出诊断包」入口（契约第 11 节）。
   独立成组件，避免在 App.vue 连接失败态追加脚本逻辑。 */
const props = defineProps({
  root: { type: String, default: "" },
});

const busy = ref(false);

async function onExport() {
  if (busy.value) return;
  busy.value = true;
  try {
    await exportDiagnostics(props.root);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <m3e-button variant="text" class="gate-diag" :disabled="busy" @click="onExport">
    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">bug_report</span>
    {{ busy ? "导出中…" : "导出诊断包" }}
  </m3e-button>
</template>

<style scoped>
.gate-diag {
  margin-top: -4px;
}
</style>
