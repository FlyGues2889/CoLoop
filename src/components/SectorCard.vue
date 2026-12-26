<script setup>
import { computed } from "vue";
import AgentLogo from "./AgentLogo.vue";
import { markdownToPlain } from "../lib/markdown.js";

const props = defineProps({
  sector: { type: Object, required: true },
  label: { type: String, default: "" },
  state: { type: Object, default: null },
  agents: { type: Array, default: () => [] },
  width: { type: Number, default: 140 },
  dimmed: { type: Boolean, default: false },
  locked: { type: Boolean, default: false },
  writable: { type: Boolean, default: false },
  live: { type: Object, default: null },
  badges: { type: Array, default: () => [] },
  heat: { type: String, default: "" },
  related: { type: Number, default: 0 },
  highlight: { type: Boolean, default: false },
  showAgents: { type: Boolean, default: true },
  langRank: { type: Array, default: () => [] },
});

defineEmits(["pick", "hover", "leave"]);

const AGENT_NAMES = { opencode: "OpenCode", workbuddy: "WorkBuddy", dsh: "DSH", doubao: "豆包" };
function agentName(id) {
  return AGENT_NAMES[id] || id || "未知";
}

const style = computed(() => {
  const s = {};
  if (props.width) s.width = Math.round(props.width) + "px";
  if (props.heat) s.background = props.heat;
  return s;
});

const shownAgents = computed(() => props.agents.slice(0, 3));
const moreAgents = computed(() => Math.max(0, props.agents.length - shownAgents.value.length));

const pct = (l) => Math.max(3, Math.round((l.share || 0) * 100)) + "%";

function colorFor(name) {
  const i = (props.langRank || []).indexOf(name);
  return `var(--lang-${i < 0 ? 6 : i + 1})`;
}

function sizeText(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}
</script>

<template>
  <button
    type="button"
    class="sec nav-item"
    :class="[
      state?.cls || '',
      { dimmed, locked, writable, highlight, live: !!live, custom: sector.custom },
    ]"
    :style="style"
    :data-sid="sector.id"
    :aria-label="`${label} 板块，${sector.files} 个文件`"
    :title="markdownToPlain(sector.desc) || sector.name"
    @click="$emit('pick', sector)"
    @mouseenter="$emit('hover', sector.id)"
    @mouseleave="$emit('leave')"
    @focus="$emit('hover', sector.id)"
    @blur="$emit('leave')"
  >
    <span class="sec-top">
      <span v-if="sector.pinned" class="material-symbols-rounded pin" aria-hidden="true">push_pin</span>
      <span v-if="sector.icon" class="material-symbols-rounded sec-icon" aria-hidden="true">{{ sector.icon }}</span>
      <span class="sec-name">{{ label }}</span>
      <span v-if="locked" class="sec-lock material-symbols-rounded" aria-hidden="true" title="不在 Agent 可写范围">lock</span>
      <span
        v-if="state"
        class="sec-state"
        :class="state.cls"
        role="img"
        :title="state.label"
        :aria-label="state.label"
      >
        <span
          :class="[state.fill ? 'material-symbols-rounded-fill' : 'material-symbols-rounded', { spin: state.spin }]"
          aria-hidden="true"
        >{{ state.icon }}</span>
      </span>
    </span>

    <span class="sec-meta">{{ sector.files }} 文件 · {{ sizeText(sector.bytes) }}</span>

    <span class="sec-bar" aria-hidden="true">
      <span
        v-for="l in (sector.langs || []).slice(0, 5)"
        :key="l.name"
        :style="{ width: pct(l), background: colorFor(l.name) }"
      ></span>
      <span v-if="!(sector.langs || []).length" class="sec-bar-empty"></span>
    </span>

    <span v-if="live" class="sec-live">
      <span class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
      <span class="sec-live-text">{{ live.stage }}</span>
      <span class="sec-live-time">{{ live.elapsed }}</span>
    </span>
    <span v-else-if="badges.length || writable" class="sec-badges">
      <span v-if="writable" class="sbadge ok" title="Agent 可写范围">可写</span>
      <span v-for="b in badges.slice(0, 3)" :key="b.text" class="sbadge" :class="b.tone || 'neutral'" :title="b.title || b.text">
        <span v-if="b.icon" class="material-symbols-rounded" aria-hidden="true">{{ b.icon }}</span>{{ b.text }}
      </span>
    </span>

    <span class="sec-agents">
      <span class="sec-agents-info" :class="{ empty: !showAgents || !agents.length }">
        <template v-if="showAgents && agents.length">
          <AgentLogo
            v-for="a in shownAgents"
            :key="a.agent"
            :agent="a.agent"
            :size="18"
            class="sec-agent"
            :class="a.active ? 'active' : 'past'"
            :title="`${agentName(a.agent)} · ${a.active ? '执行中' : '经手过'}`"
          />
          <span v-if="moreAgents" class="sec-agent-more" :title="`还有 ${moreAgents} 个 Agent`">+{{ moreAgents }}</span>
        </template>
        <span v-if="related" class="sec-related" :title="`关联 ${related} 个板块`">
          <span class="material-symbols-rounded" aria-hidden="true">hub</span>{{ related }}
        </span>
      </span>
    </span>
  </button>
</template>

<style scoped>
.sec {
  display: flex;
  flex-direction: column;
  gap: 5px;
  height: 122px;
  padding: 10px 12px 9px;
  border: none;
  border-radius: var(--r-lg);
  background: var(--surface-container-low);
  box-shadow: inset 0 0 0 1px var(--outline-variant);
  color: var(--on-surface);
  text-align: left;
  overflow: hidden;
  position: relative;
  transition: background var(--dur-effects) var(--ease-effects),
    box-shadow var(--dur-effects) var(--ease-effects),
    opacity var(--dur-effects) var(--ease-effects),
    transform var(--dur-spatial-fast) var(--ease-spatial-fast);
}

.sec:hover {
  background: var(--surface-container-high);
  transform: translateY(-1px);
}

.sec:active {
  background: color-mix(in srgb, var(--primary) 10%, var(--surface-container-high));
  transform: scale(0.98);
}

.sec.busy {
  box-shadow: inset 0 0 0 2px var(--tertiary);
}

.sec.dirty {
  box-shadow: inset 0 0 0 2px var(--warn);
}

.sec.failed {
  box-shadow: inset 0 0 0 2px var(--error);
}

.sec.critical {
  box-shadow: inset 0 0 0 2px var(--error);
}

.sec.review {
  box-shadow: inset 0 0 0 2px var(--primary);
}

.sec.dimmed {
  opacity: 0.24;
  filter: grayscale(0.75);
}

.sec.locked {
  opacity: 0.42;
  filter: grayscale(0.6);
}

.sec.locked:hover {
  opacity: 0.8;
  filter: none;
}

.sec.highlight {
  background: var(--surface-container-high);
  box-shadow: inset 0 0 0 1px var(--outline-variant), 0 0 0 2px var(--primary);
}

.sec.writable {
  box-shadow: inset 0 0 0 2px var(--ok, #2f6a43);
}

.sec.live {
  box-shadow: inset 0 0 0 2px var(--tertiary);
  background: color-mix(in srgb, var(--tertiary-container) 32%, var(--surface-container-low));
}

.sec-top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 22px;
}

.pin {
  font-size: 13px;
  color: var(--primary);
  flex: none;
}

.sec-icon {
  font-size: 16px;
  color: var(--on-surface-variant);
  flex: none;
}

.sec-name {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sec-lock {
  font-size: 14px;
  color: var(--on-surface-variant);
  flex: none;
}

.sec-state {
  width: 22px;
  height: 22px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-sm);
}

.sec-state .material-symbols-rounded,
.sec-state .material-symbols-rounded-fill {
  font-size: 18px;
}

.sec-state.busy {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.sec-state.dirty {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.sec-state.wait {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.sec-state.review {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.sec-state.failed {
  background: var(--error-container);
  color: var(--on-error-container);
}

.sec-meta {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  white-space: nowrap;
}

.sec-bar {
  display: flex;
  gap: 2px;
  height: 3px;
  border-radius: var(--r-full);
  overflow: hidden;
  flex: none;
}

.sec-bar > span {
  display: block;
  height: 100%;
  flex: none;
  border-radius: var(--r-full);
}

.sec-bar-empty {
  flex: 1;
  background: var(--outline-variant);
  opacity: 0.5;
}

.sec-badges,
.sec-live {
  display: flex;
  align-items: center;
  gap: 4px;
  height: 18px;
  min-width: 0;
  overflow: hidden;
  flex: none;
}

.sbadge {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 0 5px;
  border-radius: var(--r-full);
  font-size: 12px;
  line-height: 16px;
  white-space: nowrap;
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  flex: none;
}

.sbadge .material-symbols-rounded {
  font-size: 11px;
}

.sbadge.ok {
  background: var(--ok-container, #d7f0dd);
  color: var(--on-ok-container, #13512d);
}

.sbadge.warn {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.sbadge.bad {
  background: var(--error-container);
  color: var(--on-error-container);
}

.sbadge.accent {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.sbadge.cool {
  background: var(--surface-container-highest);
  color: var(--on-surface-variant);
}

.sec-live {
  color: var(--tertiary);
  font-size: 12px;
  line-height: 18px;
}

.sec-live .material-symbols-rounded {
  font-size: 13px;
  flex: none;
}

.sec-live-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: 1;
  min-width: 0;
}

.sec-live-time {
  flex: none;
  font-size: 11px;
}

.sec-agents {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  height: 20px;
  margin-top: auto;
  flex: none;
}

.sec-agents-info {
  display: flex;
  align-items: center;
  gap: 0.4rem;
  min-width: 0;
  flex: 1;
  /* 不裁剪子项：执行中 Agent 的外圈高亮环需要完整显示 */
  overflow: visible;
}

.sec-agents-info.empty {
  visibility: hidden;
}


.sec-agents-info .sec-agent {
  border-radius: 5px;
  transition: opacity var(--dur-effects) var(--ease-effects),
    box-shadow var(--dur-effects) var(--ease-effects);
}

.sec-agents-info .sec-agent.past {
  opacity: 0.42;
}

.sec-agents-info .sec-agent.past:hover {
  opacity: 0.72;
}

.sec-agents-info .sec-agent.active {
  opacity: 1;
  box-shadow: 0 0 0 2px var(--surface-container-low), 0 0 0 3.5px var(--tertiary);
}

.sec-agents-info .sec-agent-more {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  height: 18px;
  min-width: 18px;
  padding: 0 4px;
  border-radius: 5px;
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 1;
  font-weight: 600;
}

.sec-related {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  font-size: 12px;
  line-height: 16px;
  color: var(--primary);
}

.sec-related .material-symbols-rounded {
  font-size: 12px;
}

.spin {
  animation: sec-spin 0.9s linear infinite;
}

@keyframes sec-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}

:global(html[data-theme="dark"]) .sbadge.ok {
  background: var(--ok-container);
  color: var(--on-ok-container);
}
</style>