<script setup>
import { ref, computed, watch, nextTick, onUnmounted } from "vue";

const props = defineProps({
  modelValue: { type: [String, Number], default: "" },
  options: { type: Array, default: () => [] },
  disabled: { type: Boolean, default: false },
  id: { type: String, default: "" },
  ariaLabel: { type: String, default: "" },
});
const emit = defineEmits(["update:modelValue"]);

const rootEl = ref(null);
const menuEl = ref(null);
const open = ref(false);
const menuStyle = ref({});

const selected = computed(
  () => props.options.find((o) => o.value === props.modelValue) || null
);
const label = computed(() => selected.value?.label ?? String(props.modelValue ?? ""));

function position() {
  const el = rootEl.value;
  if (!el) return;
  const r = el.getBoundingClientRect();
  const gap = 4;
  const spaceBelow = window.innerHeight - r.bottom - gap;
  const spaceAbove = r.top - gap;
  const below = spaceBelow >= 220 || spaceBelow >= spaceAbove;
  const maxHeight = Math.max(120, Math.min(300, below ? spaceBelow : spaceAbove));
  menuStyle.value = {
    left: `${Math.max(8, Math.min(r.left, window.innerWidth - r.width - 8))}px`,
    width: `${r.width}px`,
    maxHeight: `${maxHeight}px`,
    ...(below
      ? { top: `${r.bottom + gap}px` }
      : { bottom: `${window.innerHeight - r.top + gap}px` }),
  };
}

function onDocPointer(e) {
  if (!open.value) return;
  if (rootEl.value?.contains(e.target) || menuEl.value?.contains(e.target)) return;
  close();
}

function onViewportChange() {
  if (open.value) position();
}

function bind() {
  document.addEventListener("pointerdown", onDocPointer, true);
  window.addEventListener("resize", onViewportChange);
  window.addEventListener("scroll", onViewportChange, true);
}

function unbind() {
  document.removeEventListener("pointerdown", onDocPointer, true);
  window.removeEventListener("resize", onViewportChange);
  window.removeEventListener("scroll", onViewportChange, true);
}

function openMenu() {
  if (props.disabled || open.value) return;
  position();
  open.value = true;
  bind();
  nextTick(() => {
    position();
    menuEl.value?.querySelector(".sel-option.on:not(:disabled), .sel-option:not(:disabled)")?.focus();
  });
}

function close(restoreFocus = false) {
  if (!open.value) return;
  open.value = false;
  unbind();
  if (restoreFocus) rootEl.value?.querySelector(".sel-btn")?.focus();
}

function toggle() {
  if (open.value) close();
  else openMenu();
}

function choose(option) {
  if (option.disabled) return;
  emit("update:modelValue", option.value);
  close(true);
}

function onTriggerKey(e) {
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    openMenu();
  } else if (e.key === "Escape" && open.value) {
    e.preventDefault();
    close();
  }
}

function onMenuKey(e) {
  const items = [...(menuEl.value?.querySelectorAll(".sel-option:not(:disabled)") || [])];
  if (!items.length) return;
  const idx = items.indexOf(document.activeElement);
  if (e.key === "ArrowDown") {
    e.preventDefault();
    items[(idx + 1) % items.length]?.focus();
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    items[(idx - 1 + items.length) % items.length]?.focus();
  } else if (e.key === "Home") {
    e.preventDefault();
    items[0]?.focus();
  } else if (e.key === "End") {
    e.preventDefault();
    items[items.length - 1]?.focus();
  } else if (e.key === "Escape") {
    e.preventDefault();
    close(true);
  } else if (e.key === "Tab") {
    close();
  }
}

watch(
  () => props.disabled,
  (v) => {
    if (v) close();
  }
);
watch(
  () => props.options,
  () => {
    if (open.value) nextTick(position);
  }
);

onUnmounted(unbind);
</script>

<template>
  <div ref="rootEl" class="sel">
    <button
      :id="id || undefined"
      type="button"
      class="sel-btn input"
      :class="{ open }"
      :disabled="disabled"
      role="combobox"
      aria-haspopup="listbox"
      :aria-expanded="open"
      :aria-label="ariaLabel || undefined"
      @click="toggle"
      @keydown="onTriggerKey"
    >
      <span class="sel-value">{{ label }}</span>
      <span class="msr sel-caret" aria-hidden="true">expand_more</span>
    </button>

    <Teleport to="body">
      <div
        v-if="open"
        ref="menuEl"
        class="sel-menu"
        role="listbox"
        :style="menuStyle"
        @keydown="onMenuKey"
      >
        <button
          v-for="o in options"
          :key="`${o.value}`"
          type="button"
          class="sel-option"
          :class="{ on: o.value === modelValue }"
          role="option"
          :aria-selected="o.value === modelValue"
          :disabled="o.disabled"
          @click="choose(o)"
        >
          <span class="sel-check msr-fill" aria-hidden="true">{{ o.value === modelValue ? "done" : "" }}</span>
          <span class="sel-label">{{ o.label }}</span>
        </button>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.sel {
  position: relative;
  width: 100%;
}

.sel-btn {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding-right: 38px;
  border: none;
  text-align: left;
  cursor: default;
  background-image: none;
}

.sel-btn.open {
  background-color: var(--surface-container-lowest);
  box-shadow: 0 0 0 2px var(--primary);
}

.sel-btn:disabled {
  opacity: 0.38;
}

.sel-value {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sel-caret {
  position: absolute;
  right: 12px;
  top: 50%;
  transform: translateY(-50%);
  font-size: 20px;
  color: var(--on-surface-variant);
  pointer-events: none;
  transition: transform var(--dur-effects) var(--ease-effects);
}

.sel-btn.open .sel-caret {
  transform: translateY(-50%) rotate(180deg);
}

.sel-menu {
  position: fixed;
  z-index: 80;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 6px;
  overflow-y: auto;
  overscroll-behavior: contain;
  border-radius: var(--r-md);
  background: var(--surface-container-high);
  box-shadow: var(--elevation-3);
  animation: sel-in var(--dur-spatial-fast) var(--ease-spatial-fast) both;
  transform-origin: top center;
}

@keyframes sel-in {
  from {
    opacity: 0;
    transform: scale(0.96) translateY(-4px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

.sel-option {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-height: 38px;
  padding: 0 10px;
  border: none;
  border-radius: var(--r-sm);
  background: transparent;
  color: var(--on-surface);
  font-size: 13.5px;
  text-align: left;
  transition: background var(--dur-effects) var(--ease-effects);
}

.sel-option:hover:not(:disabled),
.sel-option:focus-visible {
  background: var(--surface-container-highest);
  outline: none;
}

.sel-option.on {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-weight: 600;
}

.sel-option:disabled {
  opacity: 0.38;
}

.sel-check {
  width: 16px;
  flex: none;
  font-size: 16px;
  color: var(--primary);
}

.sel-option.on .sel-check {
  color: var(--on-secondary-container);
}

.sel-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
