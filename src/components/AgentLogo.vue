<script setup>
import { computed } from "vue";
import opencodeLight from "../assets/logos/opencode-light.svg";
import opencodeDark from "../assets/logos/opencode-dark.svg";
import workbuddy from "../assets/logos/workbuddy.svg";
import deepseek from "../assets/logos/deepseek.svg";
import doubao from "../assets/logos/doubao.svg";

const props = defineProps({
  agent: { type: String, default: "" },
  size: { type: Number, default: 18 },
});

const isOpenCode = computed(() => props.agent === "opencode");
const single = computed(() => {
  switch (props.agent) {
    case "workbuddy":
      return workbuddy;
    case "dsh":
      return deepseek;
    case "doubao":
      return doubao;
    default:
      return null;
  }
});
</script>

<template>
  <span class="alogo" :style="{ width: size + 'px', height: size + 'px' }" aria-hidden="true">
    <template v-if="isOpenCode">
      <img class="only-light" :src="opencodeLight" alt="" />
      <img class="only-dark" :src="opencodeDark" alt="" />
    </template>
    <img v-else-if="single" :src="single" alt="" />
    <span v-else class="alogo-fallback">{{ (agent || "?").slice(0, 1).toUpperCase() }}</span>
  </span>
</template>

<style scoped>
.alogo {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  overflow: hidden;
}

.alogo img {
  width: 100%;
  height: 100%;
  object-fit: contain;
  display: block;
  pointer-events: none;
}

.alogo img.only-dark {
  display: none;
}

:global(html[data-theme="dark"]) .alogo img.only-light {
  display: none;
}
:global(html[data-theme="dark"]) .alogo img.only-dark {
  display: block;
}

.alogo-fallback {
  font-size: 11px;
  font-weight: 700;
  color: var(--on-surface-variant);
}
</style>
