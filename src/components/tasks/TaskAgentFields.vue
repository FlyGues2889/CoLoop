<script setup>
import { reactive, computed } from "vue";
import ComboPicker from "../combos/ComboPicker.vue";

/* 执行配置字段：执行 Agent / 模型 / 思考强度。
   普通任务表单第 2 步与协作组拆分的「统一配置」面板共用同一套 DOM 与交互。 */
const props = defineProps({
  ctx: { type: Object, required: true },
});
const ctx = reactive(props.ctx);
const comboRoot = computed(() => {
  const r = ctx.root;
  if (typeof r === "function") return r();
  if (r && typeof r === "object" && r.value != null) return r.value;
  return r || "";
});
</script>

<template>
  <m3e-list variant="segmented" class="form-list" aria-label="执行配置">
    <ComboPicker
      v-if="ctx.editing"
      :root="comboRoot"
      :agents="ctx.agents"
      :form="ctx.editing"
      :model-options="ctx.modelSelectOptions"
      :thought-options="ctx.thoughtOptions"
      :pick-agent="ctx.pickAgent"
      :set-model="ctx.setEditModel"
      :set-thought="ctx.setEditThought"
      :ensure-models="ctx.ensureModels"
    />
    <m3e-list-item class="form-item" data-task-field="agent">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
      <h3 class="fl-title">执行 Agent</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-radio-group
          class="agent-radios"
          aria-label="执行 Agent"
          @change="ctx.pickAgent(ctx.agents.find((a) => a.id === $event.target.value))"
        >
          <label
            v-for="a in ctx.selectableAgents"
            :key="a.id"
            class="agent-radio"
            :class="{ on: ctx.editing.agent === a.id }"
          >
            <m3e-radio :value="a.id" :checked="ctx.editing.agent === a.id"></m3e-radio>
            <span class="agent-radio-name">{{ a.display }}</span>
          </label>
        </m3e-radio-group>
        <p v-if="ctx.fieldErrors?.agent" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ ctx.fieldErrors.agent }}</span>
        </p>
      </div>
    </m3e-list-item>
    <m3e-list-item class="form-item">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">memory</span>
      <h3 class="fl-title">模型</h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-dropdown
          label="模型"
          hide-label
          hide-subscript="always"
          :value="ctx.editing.model || ctx.DEFAULT_OPT"
          @change="ctx.setEditModel($event.target.value)"
        >
          <template v-if="ctx.editDdReady">
            <m3e-option
              v-for="o in ctx.modelSelectOptions(ctx.editing.agent)"
              :key="o.value"
              :value="o.value"
              :disabled="o.disabled"
            >
              {{ o.label }}
            </m3e-option>
          </template>
        </m3e-dropdown>
      </div>
    </m3e-list-item>
    <m3e-list-item class="form-item">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">psychology</span>
      <h3 class="fl-title">
        思考强度{{ ctx.thoughtInfo(ctx.editing.agent)?.name ? ` · ${ctx.thoughtInfo(ctx.editing.agent).name}` : "" }}
      </h3>
      <div slot="supporting-text" class="fl-body">
        <m3e-dropdown
          label="思考强度"
          hide-label
          hide-subscript="always"
          :value="ctx.editing.thoughtLevel || ctx.DEFAULT_OPT"
          :disabled="!ctx.thoughtOptions(ctx.editing.agent).length"
          @change="ctx.setEditThought($event.target.value)"
        >
          <template v-if="ctx.editDdReady">
            <m3e-option
              v-for="o in ctx.thoughtSelectOptions(ctx.editing.agent)"
              :key="o.value"
              :value="o.value"
              :disabled="o.disabled"
            >
              {{ o.label }}
            </m3e-option>
          </template>
        </m3e-dropdown>
      </div>
    </m3e-list-item>
  </m3e-list>
</template>