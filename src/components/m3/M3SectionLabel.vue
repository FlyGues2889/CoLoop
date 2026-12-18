<template>
  <div class="m3-section-label">
    <span class="m3-section-label__text"><slot /></span>
    <slot name="trailing" />
  </div>
</template>

<style scoped>
.m3-section-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin: 22px 4px 8px;
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
  letter-spacing: 0.01em;
  color: var(--on-surface-variant);
}

.m3-section-label__text {
  min-width: 0;
}
</style>