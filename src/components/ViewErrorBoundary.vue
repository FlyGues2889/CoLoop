<script setup>
import { onErrorCaptured, provide, ref } from "vue";
import EmptyState from "./EmptyState.vue";

const props = defineProps({
  title: { type: String, default: "页面" },
});

const error = ref(null);
const attempt = ref(0);

/* 单个分页的渲染 / setup / 生命周期异常只落在本分页内：展示错误信息与重试按钮，
   不让异常冒泡成整块内容区白屏（async 组件的 errorComponent 只兜动态 import 失败，
   兜不住组件内的运行时异常）。返回 false 阻止继续向上冒泡。 */
onErrorCaptured((err, _instance, info) => {
  if (!error.value) {
    error.value = err instanceof Error ? err : new Error(String(err));
    console.error(`[view-error] ${props.title} · ${info}`, err);
  }
  return false;
});

/* 重试：清掉错误并换 key 强制重新挂载当前分页（async 组件会重新拉取模块） */
function retry() {
  error.value = null;
  attempt.value += 1;
}
provide("viewBoundaryRetry", retry);
</script>

<template>
  <EmptyState
    v-if="error"
    class="view-error"
    icon="error"
    :title="`${title}显示出错`"
    :sub="error.message || String(error)"
    role="alert"
  >
    <m3e-button variant="tonal" size="small" @click="retry">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">refresh</span>重试
    </m3e-button>
  </EmptyState>
  <div v-else :key="attempt" class="view-boundary">
    <slot />
  </div>
</template>

<style scoped>
/* 不生成盒子，子页面在内容区里的布局与没有边界时完全一致 */
.view-boundary {
  display: contents;
}

.view-error {
  min-height: 100%;
}
</style>