<script setup>
import { computed, reactive } from "vue";
import { PERMISSION_PRESETS } from "../../lib/presets.js";

/* 任务表单：权限预设四档选择（取代旧的「无人值守」开关） */
const props = defineProps({
  ctx: { type: Object, required: true },
});
const ctx = reactive(props.ctx);

const activePreset = computed(
  () => PERMISSION_PRESETS.find((p) => p.id === ctx.editing?.permissionPreset) || PERMISSION_PRESETS[0]
);
</script>

<template>
  <m3e-list-item class="form-item preset-setting">
    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">verified_user</span>
    <h3 class="fl-title">权限预设</h3>
    <div slot="supporting-text" class="fl-body">
      <m3e-filter-chip-set class="chips preset-chips" aria-label="权限预设">
        <m3e-filter-chip
          v-for="p in PERMISSION_PRESETS"
          :key="p.id"
          :value="p.id"
          :selected="ctx.editing?.permissionPreset === p.id"
          @change="ctx.setPermissionPreset(p.id)"
        >
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">{{ p.icon }}</span>
          {{ p.label }}
        </m3e-filter-chip>
      </m3e-filter-chip-set>
      <p class="fl-hint">{{ activePreset.hint }}</p>
    </div>
  </m3e-list-item>
</template>
