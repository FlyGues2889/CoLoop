<script setup>
import { computed, ref, watch } from "vue";

/* 批量操作的状态条：进度 / 结果摘要 / 明细折叠 / 关闭，空闲时完全不占位。
   两种宿主共用同一份呈现：
   - 任务页筛选行下（默认，卡片式）
   - 小区域 list 的操作按钮组 item 下方（flush：去掉外层边框与底色，交给 list item 承载） */
const props = defineProps({
  hub: { type: Object, required: true },
  flush: { type: Boolean, default: false },
});
const runner = computed(() => props.hub.runner);
const detailOpen = ref(false);
/* 单条明细展开集合（按「outcome + 序号」索引，避免切结果后残留） */
const expanded = ref(new Set());

const active = computed(() => runner.value.running || !!runner.value.result);

const pct = computed(() => {
  const p = runner.value.progress;
  if (!p || !p.total) return 0;
  return Math.max(0, Math.min(100, Math.round((p.done / p.total) * 100)));
});

const tone = computed(() => {
  if (runner.value.running) return "running";
  return runner.value.result?.tone || "ok";
});

const icon = computed(() => {
  if (runner.value.running) return "progress_activity";
  if (tone.value === "bad") return "error";
  if (tone.value === "warn") return "warning";
  return "check_circle";
});

const title = computed(() => {
  if (runner.value.running) {
    const p = runner.value.progress || { label: "", done: 0, total: 0 };
    return `正在批量${p.label} ${p.done}/${p.total}`;
  }
  return runner.value.result?.title || "";
});

/* 明细排序：失败在前（最需要看），其次跳过，最后成功；同类保持原始顺序 */
const items = computed(() => {
  const list = runner.value.result?.items || [];
  const rank = { failed: 0, skipped: 1, ok: 2 };
  return list
    .map((it, i) => ({ it, i }))
    .sort((a, b) => (rank[a.it.outcome] ?? 3) - (rank[b.it.outcome] ?? 3) || a.i - b.i)
    .map((x) => x.it);
});

const itemCount = computed(() => items.value.length);

function outcomeIcon(outcome) {
  if (outcome === "ok") return "check_circle";
  if (outcome === "skipped") return "skip_next";
  return "error";
}

function keyOf(it, i) {
  return `${it.id ?? "x"}-${it.outcome || ""}-${i}`;
}

function isExpanded(it, i) {
  return expanded.value.has(keyOf(it, i));
}

function toggleItem(it, i) {
  if (!it?.reason) return;
  const k = keyOf(it, i);
  const next = new Set(expanded.value);
  if (next.has(k)) next.delete(k);
  else next.add(k);
  expanded.value = next;
}

watch(active, (on) => {
  if (!on) {
    detailOpen.value = false;
    expanded.value = new Set();
  }
});
watch(
  () => runner.value.result,
  () => { expanded.value = new Set(); }
);

function dismiss() {
  detailOpen.value = false;
  expanded.value = new Set();
  runner.value.clearResult();
}
</script>

<template>
  <div
    v-if="active"
    class="task-batch-strip"
    :class="[tone, { flush, 'with-detail': detailOpen && itemCount }]"
    role="status"
    aria-live="polite"
  >
    <div class="strip-row">
      <span class="material-symbols-rounded strip-ic" :class="{ spin: runner.running }" aria-hidden="true">{{ icon }}</span>
      <span class="strip-title" :title="title">{{ title }}</span>
      <template v-if="runner.running">
        <span class="strip-bar" aria-hidden="true"><i :style="{ width: `${pct}%` }"></i></span>
        <span v-if="runner.progress?.failed" class="strip-fail-note">已失败 {{ runner.progress.failed }} 个</span>
      </template>
      <span class="grow"></span>
      <div v-if="!runner.running" class="strip-actions">
        <m3e-button
          v-if="itemCount"
          variant="text"
          size="extra-small"
          :aria-expanded="detailOpen"
          @click="detailOpen = !detailOpen"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ detailOpen ? "expand_less" : "expand_more" }}</span>
          {{ detailOpen ? "收起明细" : `明细 ${itemCount}` }}
        </m3e-button>
        <m3e-button variant="text" size="extra-small" @click="dismiss">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">close</span>
          关闭
        </m3e-button>
      </div>
    </div>

    <div v-if="detailOpen && itemCount && !runner.running" class="strip-detail">
      <div
        v-for="(it, i) in items"
        :key="keyOf(it, i)"
        class="strip-item"
        :class="[it.outcome, { expandable: !!it.reason, expand: isExpanded(it, i) }]"
        :aria-expanded="it.reason ? isExpanded(it, i) : undefined"
        :title="it.reason ? (isExpanded(it, i) ? '点击收起原因' : '点击展开原因') : undefined"
        @click="toggleItem(it, i)"
      >
        <span class="material-symbols-rounded strip-item-ic" aria-hidden="true">{{ outcomeIcon(it.outcome) }}</span>
        <span class="strip-item-title" :title="it.title">{{ it.title }}</span>
        <span v-if="it.reason" class="strip-item-reason" :title="it.reason">{{ it.reason }}</span>
      </div>
    </div>
  </div>
</template>