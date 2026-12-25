<script setup>
import { ref, computed, watch, inject } from "vue";
import AgentLogo from "./AgentLogo.vue";
import { entryOf } from "../composables/useProjectScan.js";
import { usageStore, computeUsageSummary } from "../composables/useUsageSummary.js";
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
const placeholder = USAGE_PLACEHOLDER;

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
const computedAtText = computed(() => {
  const ts = usageStore.scannedAt;
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return "";
  return d.toLocaleString("zh-CN", {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
});
const buttonText = computed(() => {
  if (loading.value) return "计算中…";
  return usageStore.loaded ? "重新计算" : "开始计算";
});

/* 只有点击计算按钮才触发扫描；计算中按钮禁用并忽略重复点击 */
function compute() {
  if (loading.value) return;
  computeUsageSummary().catch(() => {});
}
</script>

<template>
  <div class="usage-pane">
    <m3e-list variant="segmented" class="usage-list seg-list" aria-label="用量计算">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">calculate</span>
        <span class="usage-name">用量计算</span>
        <m3e-button
          slot="trailing"
          variant="filled"
          size="small"
          :disabled="loading"
          :aria-label="buttonText"
          :title="loading ? '正在计算用量' : '汇总审计库中的 usage_update 事件'"
          @click="compute"
        >
          <m3e-loading-indicator
            v-if="loading"
            class="btn-loader"
            variant="contained"
            aria-hidden="true"
          ></m3e-loading-indicator>
          <span v-else class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
            usageStore.loaded ? "refresh" : "play_arrow"
          }}</span>
          {{ buttonText }}
        </m3e-button>
        <span slot="supporting-text" class="usage-sub">
          <template v-if="loading">{{ progressText }} · 正在读取审计库 usage_update 事件</template>
          <template v-else-if="usageStore.loaded">
            已汇总审计库 {{ summary.totals.events }} 条 usage_update 事件 ·
            {{ summary.totals.sessions }} 个会话<template v-if="summary.totals.replaySkipped">
              · 已忽略 {{ summary.totals.replaySkipped }} 条回放重复</template>
            <template v-if="computedAtText"> · 计算于 {{ computedAtText }}</template>
          </template>
          <template v-else>默认不计算，点击「开始计算」后汇总审计库 usage_update 事件</template>
        </span>
      </m3e-list-item>

      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">tune</span>
        <span class="usage-name">汇总维度</span>
        <div slot="supporting-text" class="usage-dims-row">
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
        </div>
      </m3e-list-item>

      <m3e-list-item v-if="loading">
        <m3e-loading-indicator
          slot="leading"
          class="status-loader"
          variant="contained"
          aria-hidden="true"
        ></m3e-loading-indicator>
        <span class="usage-name">{{ progressText }}</span>
        <span slot="supporting-text" class="usage-sub">正在汇总会话中的用量事件，完成后展示结果</span>
      </m3e-list-item>

      <m3e-list-item v-else-if="usageStore.error && !hasRows">
        <span slot="leading" class="material-symbols-rounded usage-ic bad" aria-hidden="true">error</span>
        <span class="usage-name">读取审计库用量失败</span>
        <m3e-button slot="trailing" variant="tonal" size="extra-small" :disabled="loading" @click="compute">
          重试
        </m3e-button>
        <span slot="supporting-text" class="usage-sub">{{ usageStore.error }}</span>
      </m3e-list-item>

      <m3e-list-item v-else-if="!usageStore.loaded">
        <span slot="leading" class="material-symbols-rounded usage-ic" aria-hidden="true">data_usage</span>
        <span class="usage-name">尚未计算用量</span>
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

      <m3e-list-item v-else-if="!hasRows">
        <span slot="leading" class="material-symbols-rounded usage-ic" aria-hidden="true">data_usage</span>
        <span class="usage-name">暂无用量记录</span>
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

      <template v-else>
        <m3e-list-item v-for="r in viewRows" :key="r.key">
          <AgentLogo v-if="dim === 'agent' && r.agentId" slot="leading" :agent="r.agentId" :size="22" />
          <span v-else slot="leading" class="material-symbols-rounded usage-ic" aria-hidden="true">{{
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
      </template>

      <m3e-list-item v-if="!loading && usageStore.error && hasRows">
        <span slot="leading" class="material-symbols-rounded usage-ic warn" aria-hidden="true">warning</span>
        <span class="usage-name">刷新失败，当前显示的是上次汇总结果</span>
        <span slot="supporting-text" class="usage-sub">{{ usageStore.error }}</span>
      </m3e-list-item>

      <m3e-list-item v-if="!loading && usageStore.failed">
        <span slot="leading" class="material-symbols-rounded usage-ic warn" aria-hidden="true">warning</span>
        <span class="usage-name">有 {{ usageStore.failed }} 个会话的事件读取失败</span>
        <span slot="supporting-text" class="usage-sub">这些会话未计入本次汇总</span>
      </m3e-list-item>
    </m3e-list>
  </div>
</template>

<style scoped>
.usage-pane {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

/* 与设置页详情区一致的 segmented list 令牌 */
.seg-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
}

.usage-name {
  overflow-wrap: anywhere;
}

.usage-sub {
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 18px;
}

.usage-ic {
  color: var(--on-surface-variant);
}

.usage-ic.bad {
  color: var(--error);
}

.usage-ic.warn {
  color: var(--warn);
}

.usage-dims-row {
  margin: 8px 0 2px;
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

/* 加载指示器：按钮内与状态行按行内尺寸显示 */
.btn-loader {
  --m3e-loading-indicator-container-size: 16px;
  --m3e-loading-indicator-active-indicator-size: 12.7px;
  width: 16px;
  height: 16px;
  flex: none;
  margin-right: 6px;
}

.status-loader {
  --m3e-loading-indicator-container-size: 22px;
  --m3e-loading-indicator-active-indicator-size: 17.5px;
  width: 22px;
  height: 22px;
  flex: none;
}
</style>