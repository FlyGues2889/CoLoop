<script setup>
import { computed, reactive } from "vue";
import { COLLAB_MODES, MODE_META } from "../../lib/collabModes.js";

/* 执行方式选择：单个 / 对比 / 接力 / 协作组，默认单个；编辑已有任务时只读 */
const props = defineProps({ ctx: { type: Object, required: true } });
const ctx = reactive(props.ctx);
const disabled = computed(() => ctx.editing?._mode === "edit");

function onChange(e) {
  if (disabled.value) return;
  const mode = e?.target?.dataset?.mode;
  if (mode) ctx.setCollabMode(mode);
}
</script>

<template>
  <m3e-list variant="segmented" class="form-list">
    <m3e-list-item class="form-item" data-task-field="collabMode">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">route</span>
      <h3 class="fl-title">执行方式</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-button-group variant="connected" size="extra-small" aria-label="执行方式" @change="onChange">
          <m3e-button v-for="m in COLLAB_MODES" :key="m" variant="tonal" size="extra-small" toggle
            :data-mode="m" :disabled="disabled" :selected="ctx.collabMode === m">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ MODE_META[m].icon }}</span>
            {{ MODE_META[m].label }}
          </m3e-button>
        </m3e-button-group>
        <p class="fl-hint">{{ MODE_META[ctx.collabMode]?.hint }}</p>
      </div>
    </m3e-list-item>
  </m3e-list>
</template>
