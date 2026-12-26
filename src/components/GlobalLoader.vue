<script setup>
/* 全局加载器：应用首次启动、窗口元素尚未渲染完成时铺满标题栏以下区域，
   露出自制标题栏以便拖动窗口与最小化 / 最大化 / 关闭。
   由 contained 加载指示器（m3e-loading-indicator）与实时启动阶段文案组成，
   文案由 useBootProgress 按实际执行中的步骤更新；初始化完成（proj.ready）后由父级自动隐藏。

   背景与文字使用 m3e-theme（seed #3f6e91）在浅/深色下的实际令牌值（surface-container-low /
   on-surface），按 html[data-theme] 切换，不依赖启动最初几十毫秒尚未生成的 CSS 变量：
   用 var() 时遮罩背景会透明、内部标题栏/侧栏透出。深色规则放在下面非 scoped 的 style 块里，
   避免 :global() 后代选择器被 scoped 编译吞掉。 */
defineProps({
  show: { type: Boolean, default: true },
  text: { type: String, default: "正在启动 CoLoop…" },
});
</script>

<template>
  <Transition name="gl-fade">
    <div
      v-if="show"
      class="global-loader"
      role="status"
      aria-live="polite"
      aria-busy="true"
      :aria-label="`CoLoop 正在启动，${text}`"
    >
      <m3e-loading-indicator class="gl-indicator" variant="contained" aria-hidden="true"></m3e-loading-indicator>
      <p class="gl-title">{{ text }}</p>
    </div>
  </Transition>
</template>

<style scoped>
.global-loader {
  position: absolute;
  top: var(--titlebar-h, 40px);
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 60;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 14px;
  /* 浅色：surface-container-low #f1f4f9 / on-surface #2d3339 */
  background: #f1f4f9;
  color: #2d3339;
  user-select: none;
}

.gl-indicator {
  flex: none;
  scale: 1.2;
}

.gl-title {
  margin: 1rem 0 0;
  font-size: 17px;
  line-height: 24px;
  letter-spacing: 0.01em;
  color: inherit;
  text-align: center;
  padding: 0 24px;
  max-width: 100%;
}

/* 只淡出，不淡入：出现时必须首帧完全不透明，避免遮罩渐显期间露出内部元素 */
.gl-fade-leave-active {
  transition: opacity 180ms cubic-bezier(0.2, 0, 0, 1);
  pointer-events: none;
}

.gl-fade-leave-to {
  opacity: 0;
}
</style>

<style>
/* 深色：surface-container-low #101418 / on-surface #e0e6ee（与浅色规则同样写死，启动首帧即生效） */
html[data-theme="dark"] .global-loader {
  background: #101418;
  color: #e0e6ee;
}
</style>
