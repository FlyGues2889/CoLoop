<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import AgentLogo from "./AgentLogo.vue";
import { entryOf } from "../composables/useProjectScan.js";
import {
  usageStore,
  ensureUsageSummary,
  refreshUsageSummary,
} from "../composables/useUsageSummary.js";
import {
  buildUsageSummary,
  formatTokens,
  formatCost,
  formatUsageDuration,
  USAGE_PLACEHOLDER,
} from "../lib/usageSummary.js";

const proj = inject("project", null);

/* 汇总维度：Agent / 模型 / 任务，切换后只看当前维度，数值来自同一批 usage_update 事件 */
const DIMS = [
  { id: "agent", label: "Agent", icon: "smart_toy" },
  { id: "model", label: "模型", icon: "memory" },
  { id: "task", label: "任务", icon: "task_alt" },
];
const DIM_KEY = "coloop.usageDim";
function readDim() {
  try {
    const saved = localStorage.getItem(DIM_KEY);
    if (DIMS.some((d) => d.id === saved)) return saved;
  } catch (_) {}
  return "agent";
}
const dim = ref(readDim());
watch(dim, (v) => {
  try {
    localStorage.setItem(DIM_KEY, v);
  } catch (_) {}
});

/* 任务维度：用当前项目的任务（session_id ↔ 任务）给会话定名 */
const tasks = computed(() => entryOf(proj?.root)?.tasks || []);

const summary = computed(() =>
  buildUsageSummary(usageStore.sessionUsages, { tasks: tasks.value })
);

const dimLabel = computed(() => DIMS.find((d) => d.id === dim.value)?.label || "Agent");
const loading = computed(() => usageStore.loading);

const viewRows = computed(() =>
  (summary.value[dim.value] || []).map((row) => {
    const tips = [];
    if (row.tokensMissing) tips.push(`${row.tokensMissing} 条事件缺少 token 数据，仅累加已有记录`);
    if (row.costMissing) tips.push(`${row.costMissing} 条事件缺少 cost 数据，仅累加已有记录`);
    return {
      ...row,
      tokensText: formatTokens(row.tokens),
      durationText: formatUsageDuration(row.durationMs),
      costText: formatCost(row.costParts),
      hint: tips.join("；"),
    };
  })
);

const hasRows = computed(() => viewRows.value.length > 0);
const progressText = computed(() => {
  if (!loading.value) return "";
  return usageStore.total
    ? `已汇总 ${usageStore.scanned}/${usageStore.total} 个会话`
    : "正在读取审计库…";
});
const placeholder = USAGE_PLACEHOLDER;
const emptyTitle = computed(() =>
  usageStore.loaded ? "暂无用量记录" : "暂未读取到用量记录"
);

async function reload(force = false) {
  try {
    await (force ? refreshUsageSummary() : ensureUsageSummary());
  } catch (_) {
    /* 错误信息统一记录在 usageStore.error 中，由模板展示 */
  }
}

onMounted(() => reload(false));
defineExpose({ reload });
</script>

<template>
  <m3e-card variant="filled" class="usage-card">
    <div class="usage-head">
      <div class="usage-title-wrap grow">
        <h3 class="usage-title">
          <span class="material-symbols-rounded usage-title-ic" aria-hidden="true">data_usage</span>
          用量与成本
        </h3>
        <div class="usage-sub">
          <template v-if="loading">
            {{ progressText }}，数据来自审计库 usage_update 事件
          </template>
          <template v-else-if="usageStore.loaded">
            来自审计库 {{ summary.totals.events }} 条 usage_update 事件 ·
            {{ summary.totals.sessions }} 个会话<template v-if="summary.totals.replaySkipped">
              · 已忽略 {{ summary.totals.replaySkipped }} 条回放重复</template>
          </template>
          <template v-else>来自审计库 usage_update 事件</template>
        </div>
      </div>

      <m3e-button-group
        class="usage-dims"
        variant="connected"
        size="extra-small"
        aria-label="用量汇总维度"
        @change="dim = $event.target.dataset.dim || dim"
      >
        <m3e-button
          v-for="d in DIMS"
          :key="d.id"
          :variant="dim === d.id ? 'tonal' : 'text'"
          size="extra-small"
          toggle
          :data-dim="d.id"
          :selected="dim === d.id"
          :aria-label="`按${d.label}汇总`"
          :title="`按${d.label}汇总`"
        >
          <span class="material-symbols-rounded" aria-hidden="true">{{ d.icon }}</span>
          {{ d.label }}
        </m3e-button>
      </m3e-button-group>

      <m3e-icon-button
        variant="standard"
        size="small"
        :disabled="loading"
        :aria-label="loading ? '汇总中' : '刷新用量汇总'"
        :title="loading ? '汇总中' : '刷新用量汇总'"
        @click="reload(true)"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: loading }"
          aria-hidden="true"
        >{{ loading ? "progress_activity" : "refresh" }}</span>
      </m3e-icon-button>
    </div>

    <div v-if="usageStore.error && !hasRows" class="err usage-err" role="alert">
      <span class="material-symbols-rounded" aria-hidden="true">error</span>
      <span class="grow">读取审计库用量失败：{{ usageStore.error }}</span>
      <m3e-button variant="tonal" size="extra-small" :disabled="loading" @click="reload(true)">
        重试
      </m3e-button>
    </div>

    <m3e-list variant="segmented" class="usage-list" :aria-label="`按${dimLabel}汇总的用量与成本`">
      <!-- 首次扫描中、还没有可展示的汇总行 -->
      <m3e-list-item v-if="loading && !hasRows">
        <span slot="leading" class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
        正在汇总审计库用量…
        <span slot="supporting-text" class="usage-metrics">
          <span class="usage-metric">
            <span class="usage-k">Token</span><span class="usage-v mono">{{ placeholder }}</span>
          </span>
          <span class="usage-dot" aria-hidden="true">·</span>
          <span class="usage-metric">
            <span class="usage-k">耗时</span><span class="usage-v mono">{{ placeholder }}</span>
          </span>
          <span class="usage-dot" aria-hidden="true">·</span>
          <span class="usage-metric">
            <span class="usage-k">成本</span><span class="usage-v mono">{{ placeholder }}</span>
          </span>
        </span>
      </m3e-list-item>

      <!-- 审计库没有用量记录：三项都显示占位符 -->
      <m3e-list-item v-else-if="!hasRows">
        <span slot="leading" class="material-symbols-rounded usage-row-ic" aria-hidden="true">data_usage</span>
        {{ emptyTitle }}
        <span slot="supporting-text" class="usage-metrics">
          <span class="usage-metric">
            <span class="usage-k">Token</span><span class="usage-v mono">{{ placeholder }}</span>
          </span>
          <span class="usage-dot" aria-hidden="true">·</span>
          <span class="usage-metric">
            <span class="usage-k">耗时</span><span class="usage-v mono">{{ placeholder }}</span>
          </span>
          <span class="usage-dot" aria-hidden="true">·</span>
          <span class="usage-metric">
            <span class="usage-k">成本</span><span class="usage-v mono">{{ placeholder }}</span>
          </span>
        </span>
      </m3e-list-item>

      <!-- 已有结果但还在扫描剩余会话 -->
      <m3e-list-item v-if="loading && hasRows">
        <span slot="leading" class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
        {{ progressText }}
        <span slot="supporting-text" class="usage-metrics">
          <span class="usage-count">下方为已扫描会话的汇总结果，完成后自动更新</span>
        </span>
      </m3e-list-item>

      <m3e-list-item v-for="r in viewRows" :key="r.key">
        <AgentLogo v-if="dim === 'agent' && r.agentId" slot="leading" :agent="r.agentId" :size="22" />
        <span v-else slot="leading" class="material-symbols-rounded usage-row-ic" aria-hidden="true">{{
          r.icon || "data_usage"
        }}</span>
        <span class="usage-name">{{ r.label }}</span>
        <span slot="supporting-text" class="usage-metrics">
          <span class="usage-metric" :title="r.hint || 'token 用量：usage_update 事件的 used 累加'">
            <span class="usage-k">Token</span>
            <span class="usage-v mono">{{ r.tokensText }}</span>
          </span>
          <span class="usage-dot" aria-hidden="true">·</span>
          <span class="usage-metric" title="耗时：同一会话内用量事件的最早到最晚时间">
            <span class="usage-k">耗时</span>
            <span class="usage-v mono">{{ r.durationText }}</span>
          </span>
          <span class="usage-dot" aria-hidden="true">·</span>
          <span class="usage-metric" :title="r.hint || '成本：usage_update 事件的 cost 累加'">
            <span class="usage-k">成本</span>
            <span class="usage-v mono">{{ r.costText }}</span>
          </span>
          <span class="usage-dot" aria-hidden="true">·</span>
          <span class="usage-count">
            {{ r.events }} 条<template v-if="r.sessions > 1"> · {{ r.sessions }} 个会话</template>
          </span>
        </span>
      </m3e-list-item>
    </m3e-list>

    <div v-if="usageStore.error && hasRows" class="usage-warn" role="status">
      <span class="material-symbols-rounded" aria-hidden="true">warning</span>
      刷新失败（{{ usageStore.error }}），当前显示的是上次汇总结果
    </div>
    <div v-if="usageStore.failed && !loading" class="usage-warn" role="status">
      <span class="material-symbols-rounded" aria-hidden="true">warning</span>
      有 {{ usageStore.failed }} 个会话的事件读取失败，未计入本次汇总
    </div>
  </m3e-card>
</template>

<style scoped>
.usage-card {
  margin-bottom: 12px;
  padding: 14px 14px 12px;
}

.usage-head {
  display: flex;
  align-items: flex-start;
  flex-wrap: wrap;
  gap: 8px 10px;
}

.usage-title-wrap {
  min-width: 180px;
}

.usage-title {
  margin: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 16px;
  line-height: 24px;
  font-weight: 600;
}

.usage-title-ic {
  font-size: 20px;
  color: var(--primary);
}

.usage-sub {
  margin-top: 2px;
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.usage-dims {
  --m3e-button-extra-small-container-height: 28px;
  --m3e-button-extra-small-leading-space: 7px;
  --m3e-button-extra-small-trailing-space: 7px;
  --m3e-button-extra-small-icon-label-space: 3px;
  --m3e-button-extra-small-icon-size: 16px;
  --m3e-button-extra-small-label-text-font-size: 12px;
  --m3e-button-extra-small-label-text-line-height: 16px;
}

.usage-dims .material-symbols-rounded {
  font-size: 16px;
}

.usage-list {
  flex: none;
  overflow: visible;
  margin-top: 12px;
}

.usage-name {
  overflow-wrap: anywhere;
}

.usage-row-ic {
  color: var(--on-surface-variant);
}

.usage-metrics {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 2px 6px;
  margin-top: 4px;
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.usage-metric {
  display: inline-flex;
  align-items: baseline;
  gap: 4px;
  white-space: nowrap;
}

.usage-k {
  color: var(--on-surface-variant);
}

.usage-v {
  color: var(--on-surface);
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.usage-dot {
  color: var(--outline);
}

.usage-count {
  color: var(--on-surface-variant);
  font-variant-numeric: tabular-nums;
}

.usage-err {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 12px;
  padding: 8px 10px;
  font-size: 13px;
  line-height: 18px;
}

.usage-warn {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 10px;
  padding: 6px 10px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 18px;
}

.usage-warn .material-symbols-rounded {
  font-size: 16px;
  flex: none;
}

.spin {
  animation: usage-spin 0.9s linear infinite;
}

@keyframes usage-spin {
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