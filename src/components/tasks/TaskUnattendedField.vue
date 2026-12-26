<script setup>
import { reactive } from "vue";

/* 任务设置项：放在板块步骤内，作为统一表单列表的一个 item */
const props = defineProps({
  ctx: { type: Object, required: true },
});
const ctx = reactive(props.ctx);
</script>

<template>
  <m3e-list-item class="form-item unattended-setting">
    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">verified_user</span>
    <h3 class="fl-title">无人值守模式</h3>
    <m3e-switch slot="trailing" :checked="!!(ctx.editing && ctx.editing.unattended)"
      aria-label="无人值守模式"
      @change="ctx.toggleUnattended($event.target.checked)"></m3e-switch>
    <div slot="supporting-text" class="fl-body">
      <span class="fl-hint">执行中自动允许所有操作，不再逐次询问</span>
    </div>
  </m3e-list-item>
</template>