<script setup>
import { snackState } from "../../composables/useSnackbar.js";
</script>

<template>
  <Teleport to="body">
    <div class="m3-snackbar-host" aria-live="polite" aria-atomic="true">
      <Transition name="m3-snackbar" mode="out-in">
        <div
          v-if="snackState.current"
          :key="snackState.current.id"
          class="m3-snackbar"
          role="status"
        >
          {{ snackState.current.message }}
        </div>
      </Transition>
    </div>
  </Teleport>
</template>

<style scoped>
.m3-snackbar-host {
  position: fixed;
  left: 0;
  right: 0;
  bottom: 24px;
  z-index: 200;
  display: flex;
  justify-content: center;
  padding: 0 24px;
  pointer-events: none;
}

/* From M3 (Compose Snackbar tokens): CornerExtraSmall 4dp, single-line 48dp,
   elevation Level 3, inverse-surface / inverse-on-surface。
   My design decision (not in M3): 桌面端最大宽度 560px、底部距 24px。 */
.m3-snackbar {
  pointer-events: auto;
  max-width: 560px;
  min-height: 48px;
  padding: 12px 16px;
  display: flex;
  align-items: center;
  border-radius: var(--r-xs);
  background: var(--inverse-surface);
  color: var(--inverse-on-surface);
  box-shadow: var(--elevation-3);
  font-size: 14px;
  line-height: 20px;
  letter-spacing: 0.0125em;
  overflow-wrap: anywhere;
  user-select: text;
}

/* 进入：位移/缩放走 expressive fast spatial，透明度走 fast effects（不过冲） */
.m3-snackbar-enter-active {
  transition:
    transform var(--dur-expressive-fast-spatial) var(--ease-expressive-fast-spatial),
    opacity var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects);
}

/* 离开：短距离下移并淡出，避免拖慢连续消息替换 */
.m3-snackbar-leave-active {
  transition:
    transform var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects),
    opacity var(--dur-expressive-fast-effects) var(--ease-expressive-fast-effects);
}

.m3-snackbar-enter-from {
  opacity: 0;
  transform: translateY(20px) scale(0.96);
}

.m3-snackbar-leave-to {
  opacity: 0;
  transform: translateY(8px) scale(0.98);
}

@media (prefers-reduced-motion: reduce) {
  .m3-snackbar-enter-active,
  .m3-snackbar-leave-active {
    transition: opacity 120ms linear;
  }

  .m3-snackbar-enter-from,
  .m3-snackbar-leave-to {
    transform: none;
  }
}
</style>