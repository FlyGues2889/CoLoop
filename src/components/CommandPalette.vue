<script setup>
import { ref, watch, nextTick } from "vue";
import { useCommandPalette } from "../composables/useCommandPalette.js";

/* 全局命令面板浮层：与 AppDialog 同款遮罩 + 居中卡片，遮罩从标题栏下沿开始（标题栏保持可见可拖动）。
   打开 / 选择 / 执行逻辑在 useCommandPalette.js，匹配分组在 lib/commandPalette.js。 */
const palette = useCommandPalette();
const inputEl = ref(null);

watch(
  () => palette.open.value,
  async (v) => {
    if (v) {
      await nextTick();
      inputEl.value?.focus();
    }
  }
);

function onScrim(e) {
  if (e.target === e.currentTarget) palette.close();
}

function itemClass(index) {
  return { selected: index === palette.selectedIndex.value };
}
</script>

<template>
  <!-- 投递到 m3e-theme 内部而不是 body：颜色 / 形状 / 动效令牌都声明在 m3e-theme 上，挂到 body 会全部解析为空 -->
  <Teleport to="#theme">
    <div v-if="palette.open.value" class="palette-scrim" @pointerdown="onScrim">
      <div class="palette-panel" role="dialog" aria-modal="true" aria-label="命令面板" @pointerdown.stop>
        <m3e-text-field
          ref="inputEl"
          class="palette-input"
          label="命令"
          hide-label
          placeholder="输入命令或搜索…"
          :value="palette.query.value"
          autocomplete="off"
          @input="palette.onQueryInput($event.target.value)"
        ></m3e-text-field>

        <div class="palette-list" role="listbox">
          <template v-for="g in palette.groups.value" :key="g.group">
            <div class="palette-group-title">{{ g.title }}</div>
            <m3e-list variant="segmented" class="palette-command-list">
              <m3e-list-item
                v-for="(cmd, i) in g.commands"
                :key="cmd.id"
                :class="itemClass(g.startIndex + i)"
                role="option"
                :aria-selected="g.startIndex + i === palette.selectedIndex.value"
                @click="palette.pick(cmd)"
              >
                <span slot="leading" class="material-symbols-rounded palette-ic" aria-hidden="true">{{
                  cmd.icon
                }}</span>
                <span class="palette-label">{{ cmd.label }}</span>
                <span v-if="cmd.hint" slot="supporting-text" class="palette-hint-text">{{ cmd.hint }}</span>
                <span slot="trailing" class="palette-index">{{ g.startIndex + i + 1 }}</span>
              </m3e-list-item>
            </m3e-list>
          </template>
          <div v-if="!palette.filtered.value.length" class="palette-empty">没有匹配的命令</div>
        </div>

        <div class="palette-foot">↑↓ 选择 · 回车执行 · Esc 关闭</div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
/* 遮罩与 AppDialog 一致：从标题栏下沿铺到底，标题栏仍可见可拖动 */
.palette-scrim {
  position: fixed;
  top: var(--titlebar-h, 40px);
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 1600;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
  /* 与 m3e 弹窗 ::backdrop 同款：scrim 令牌是纯黑，按 32% 混合后才不是一块黑布 */
  background: color-mix(in srgb, var(--scrim) 32%, transparent);
}

.palette-panel {
  width: min(560px, 100%);
  max-height: calc(100vh - var(--titlebar-h, 40px) - 48px);
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 20px 16px 12px;
  border-radius: var(--r-2xl, 28px);
  background: var(--surface-container-high);
  box-shadow: 0 8px 28px rgba(0, 0, 0, 0.28);
}

.palette-input {
  flex: none;
  width: 100%;
}

.palette-list {
  /* 面板高度随内容自适应、只受 max-height 约束：flex-basis 不能为 0，否则在不定高容器里列表被压成 0 高 */
  flex: 0 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.palette-group-title {
  flex: none;
  margin: 6px 4px 2px;
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
}

.palette-command-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container);
  --m3e-list-item-selected-container-color: var(--secondary-container);
  --m3e-list-item-selected-label-text-color: var(--on-secondary-container);
}

.palette-ic {
  font-size: 20px;
  line-height: 1;
}

.palette-label {
  min-width: 0;
  overflow-wrap: anywhere;
}

.palette-hint-text {
  font-size: 12px;
  color: var(--on-surface-variant);
}

.palette-index {
  font-size: 12px;
  color: var(--on-surface-variant);
  font-variant-numeric: tabular-nums;
}

.palette-foot {
  flex: none;
  padding: 2px 4px 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  text-align: right;
}

.palette-empty {
  flex: none;
  padding: 24px 8px;
  text-align: center;
  font-size: 13px;
  color: var(--on-surface-variant);
}
</style>