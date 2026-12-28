<script setup>
/* 设置页「接入」分组：初始化步骤进度与各步骤跳转 / 生成策略模板。 */
defineProps({
  steps: { type: Array, default: () => [] },
  doneCount: { type: Number, default: 0 },
  hasProject: { type: Boolean, default: false },
});

const emit = defineEmits(["init-policy", "go"]);
</script>

<template>
  <m3e-list variant="segmented" aria-label="接入进度">
    <m3e-list-item>
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">rocket_launch</span>
      初始化步骤
      <m3e-linear-progress-indicator
        slot="supporting-text"
        :value="doneCount"
        :max="steps.length"
        aria-label="接入进度"
      ></m3e-linear-progress-indicator>
    </m3e-list-item>
  </m3e-list>

  <m3e-list variant="segmented" aria-label="初始化步骤">
    <m3e-list-item v-for="s in steps" :key="s.n">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{
        s.done ? "check_circle" : "radio_button_unchecked"
      }}</span>
      {{ s.title }}
      <m3e-button
        v-if="s.n === 4 && !s.done && hasProject"
        slot="trailing"
        variant="filled"
        size="small"
        @click="emit('init-policy')"
      >
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">description</span>
        生成模板
      </m3e-button>
      <m3e-button
        v-else-if="s.action"
        slot="trailing"
        variant="text"
        size="small"
        @click="emit('go', s.tab)"
      >{{ s.action }}</m3e-button>
      <span slot="supporting-text">{{ s.desc }}</span>
    </m3e-list-item>
  </m3e-list>
</template>
