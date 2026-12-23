<script setup>
import { computed } from "vue";
import AppDialog from "./AppDialog.vue";
import { snapshotDiff } from "../sectorInsights.js";
import { fullTime } from "../composables/useClock.js";

const props = defineProps({
  open: { type: Boolean, default: false },
  snapshots: { type: Array, default: () => [] },
});
defineEmits(["close", "export"]);

const list = computed(() => props.snapshots || []);
const latest = computed(() => list.value[list.value.length - 1] || null);
const prev = computed(() => list.value[list.value.length - 2] || null);
const diff = computed(() => (latest.value ? snapshotDiff(prev.value, latest.value) : null));

function size(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}
function signed(n) {
  return (n >= 0 ? "+" : "") + n;
}
const AGENTS = { opencode: "OpenCode", workbuddy: "WorkBuddy", dsh: "DSH", doubao: "豆包" };
</script>

<template>
  <AppDialog
    :open="open"
    dismissible
    max-width="580px"
    aria-label="地图快照对比"
    @close="$emit('close')"
  >
    <template #header>
      <div class="dlg-title">地图快照</div>
      <div class="dlg-sub">
        {{ latest ? `${fullTime(latest.at)} · 共保存 ${list.length} 份` : "还没有快照" }}
      </div>
    </template>

    <div class="dlg-body">
      <p v-if="!latest" class="quiet">扫描项目后会自动记录第一份快照。</p>
      <template v-else>
        <div class="stats">
          <div class="stat"><b>{{ latest.sectors.length }}</b><span>板块</span></div>
          <div class="stat"><b>{{ latest.sectors.reduce((a, s) => a + (s.files || 0), 0) }}</b><span>文件</span></div>
          <div class="stat"><b>{{ size(latest.sectors.reduce((a, s) => a + (s.bytes || 0), 0)) }}</b><span>体积</span></div>
        </div>

        <template v-if="prev && diff">
          <div v-if="diff.added.length" class="grp-row">
            <span class="tag ok">新增</span>
            <span class="row-items">
              <span v-for="s in diff.added" :key="s.id" class="item">{{ s.name }} <i>{{ s.files }} 文件</i></span>
            </span>
          </div>
          <div v-if="diff.removed.length" class="grp-row">
            <span class="tag bad">删除</span>
            <span class="row-items">
              <span v-for="s in diff.removed" :key="s.id" class="item">{{ s.name }}</span>
            </span>
          </div>
          <div v-if="diff.renamed.length" class="grp-row">
            <span class="tag accent">改名</span>
            <span class="row-items">
              <span v-for="r in diff.renamed" :key="r.id + r.to" class="item">{{ r.from }} → {{ r.to }}</span>
            </span>
          </div>
          <div v-if="diff.changed.length" class="grp-row">
            <span class="tag neutral">体积变化</span>
            <span class="row-items col">
              <span v-for="c in diff.changed.slice(0, 8)" :key="c.id" class="item change">
                <span>{{ c.name }}</span>
                <span class="mono delta" :class="c.after >= c.before ? 'up' : 'down'">
                  {{ signed(c.after - c.before) }} B（{{ signed(c.pct) }}%）
                </span>
              </span>
            </span>
          </div>
          <div v-if="diff.firstAi.length" class="grp-row">
            <span class="tag tertiary">首次经手</span>
            <span class="row-items">
              <span v-for="s in diff.firstAi" :key="s.id" class="item">
                {{ s.name }}
                <i>{{ s.agents.map((a) => AGENTS[a] || a).join("、") }}</i>
              </span>
            </span>
          </div>
          <p
            v-if="!diff.added.length && !diff.removed.length && !diff.renamed.length && !diff.changed.length && !diff.firstAi.length"
            class="quiet"
          >
            与上一份快照相比没有变化
          </p>
        </template>
        <p v-else class="quiet">这是第一份快照，下次扫描有变化时就能对比了。</p>
      </template>
    </div>

    <template #actions>
      <m3e-button variant="text" size="small" @click="$emit('export', 'md')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">description</span>
        导出 Markdown
      </m3e-button>
      <m3e-button variant="text" size="small" @click="$emit('export', 'svg')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">image</span>
        导出 SVG
      </m3e-button>
      <m3e-button variant="filled" @click="$emit('close')">关闭</m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.dlg-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 2px 2px 4px;
}

.stats {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 8px;
}

.stat {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container);
}

.stat b {
  font-size: 18px;
  line-height: 24px;
  font-weight: 600;
}

.stat span {
  font-size: 12px;
  color: var(--on-surface-variant);
}

.grp-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.tag {
  flex: none;
  padding: 1px 8px;
  border-radius: var(--r-full);
  font-size: 12px;
  line-height: 18px;
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
}

.tag.ok {
  background: var(--ok-container);
  color: var(--on-ok-container);
}

.tag.bad {
  background: var(--error-container);
  color: var(--on-error-container);
}

.tag.accent {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.tag.tertiary {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.row-items {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 10px;
  min-width: 0;
}

.row-items.col {
  flex-direction: column;
  flex: 1;
  gap: 4px;
}

.item {
  min-width: 0;
  font-size: 13px;
  line-height: 20px;
  overflow-wrap: anywhere;
}

.item i {
  font-style: normal;
  color: var(--on-surface-variant);
  font-size: 12px;
}

.item.change {
  display: flex;
  justify-content: space-between;
  gap: 10px;
}

.item.change > span:first-child {
  min-width: 0;
}

.item.change .delta {
  flex: none;
  white-space: nowrap;
}

.delta.up {
  color: var(--primary);
}

.delta.down {
  color: var(--on-surface-variant);
}

.quiet {
  font-size: 14px;
  line-height: 20px;
}
</style>