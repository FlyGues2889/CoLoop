<script setup>
import { computed, reactive } from "vue";
import ComboPicker from "../combos/ComboPicker.vue";

/* 对比 / 接力成员编辑器：成员可增删，每项 Agent + 模型 + 思考强度；接力有序（可上下移）。
   组合预设一键填入；编辑已有任务时只读展示。 */
const props = defineProps({
  ctx: { type: Object, required: true },
  mode: { type: String, default: "compare" },
});
const ctx = reactive(props.ctx);
const isRelay = computed(() => props.mode === "relay");
const disabled = computed(() => ctx.editing?._mode === "edit");
const members = computed(() => ctx.editing?.collabMembers || []);

const comboRoot = computed(() => {
  const r = ctx.root;
  if (typeof r === "function") return r();
  if (r && typeof r === "object" && r.value != null) return r.value;
  return r || "";
});

function onAgentChange(idx, raw) {
  const agent = String(raw || "");
  ctx.updateCollabMember(idx, { agent, model: "", thoughtLevel: "", thoughtConfigId: null });
  if (agent) ctx.ensureModels(agent);
}
function onModelChange(idx, raw) {
  ctx.updateCollabMember(idx, { model: ctx.actualValue(raw) });
}
function onThoughtChange(idx, raw) {
  ctx.updateCollabMember(idx, { thoughtLevel: ctx.actualValue(raw) });
}
</script>

<template>
  <m3e-list variant="segmented" class="form-list" aria-label="成员配置">
    <ComboPicker
      v-if="!disabled"
      :root="comboRoot"
      :agents="ctx.agents"
      :form="ctx.editing"
      :model-options="ctx.modelSelectOptions"
      :thought-options="ctx.thoughtSelectOptions"
      :pick-agent="ctx.pickAgent"
      :set-model="ctx.setEditModel"
      :set-thought="ctx.setEditThought"
      :ensure-models="ctx.ensureModels"
      multi
      :members-target="ctx.editing.collabMembers"
    />

    <m3e-list-item
      v-for="(m, idx) in members"
      :key="idx"
      class="form-item member-row"
      :data-task-field="disabled ? undefined : 'collabMembers'"
    >
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">
        {{ isRelay ? "looks_one" : "person" }}
      </span>
      <h3 class="fl-title">
        {{ isRelay ? `第 ${idx + 1} 棒` : `成员 ${idx + 1}` }}
      </h3>
      <div slot="supporting-text" class="fl-body member-body">
        <div class="member-controls">
          <m3e-dropdown
            label="Agent" hide-label hide-subscript="always"
            :value="m.agent || ctx.DEFAULT_OPT"
            :disabled="disabled"
            @change="onAgentChange(idx, $event.target.value)"
          >
            <template v-if="ctx.editDdReady">
              <m3e-option :value="ctx.DEFAULT_OPT">选择 Agent</m3e-option>
              <m3e-option v-for="a in ctx.selectableAgents" :key="a.id" :value="a.id">
                {{ a.display }}
              </m3e-option>
            </template>
          </m3e-dropdown>
          <m3e-dropdown
            label="模型" hide-label hide-subscript="always"
            :value="m.model || ctx.DEFAULT_OPT"
            :disabled="disabled || !m.agent"
            @change="onModelChange(idx, $event.target.value)"
          >
            <template v-if="ctx.editDdReady">
              <m3e-option v-for="o in ctx.modelSelectOptions(m.agent)" :key="o.value" :value="o.value">
                {{ o.label }}
              </m3e-option>
            </template>
          </m3e-dropdown>
          <m3e-dropdown
            label="思考强度" hide-label hide-subscript="always"
            :value="m.thoughtLevel || ctx.DEFAULT_OPT"
            :disabled="disabled || !m.agent"
            @change="onThoughtChange(idx, $event.target.value)"
          >
            <template v-if="ctx.editDdReady">
              <m3e-option v-for="o in ctx.thoughtSelectOptions(m.agent)" :key="o.value" :value="o.value">
                {{ o.label }}
              </m3e-option>
            </template>
          </m3e-dropdown>
        </div>
        <div v-if="!disabled" class="member-actions">
          <template v-if="isRelay">
            <m3e-icon-button variant="standard" size="extra-small" aria-label="上移" title="上移"
              :disabled="idx === 0" @click="ctx.moveCollabMember(idx, 'up')">
              <span class="material-symbols-rounded" aria-hidden="true">arrow_upward</span>
            </m3e-icon-button>
            <m3e-icon-button variant="standard" size="extra-small" aria-label="下移" title="下移"
              :disabled="idx === members.length - 1" @click="ctx.moveCollabMember(idx, 'down')">
              <span class="material-symbols-rounded" aria-hidden="true">arrow_downward</span>
            </m3e-icon-button>
          </template>
          <m3e-icon-button variant="standard" size="extra-small" tone="bad" aria-label="移除成员" title="移除"
            @click="ctx.removeCollabMember(idx)">
            <span class="material-symbols-rounded" aria-hidden="true">close</span>
          </m3e-icon-button>
        </div>
      </div>
    </m3e-list-item>

    <m3e-list-item v-if="!disabled" class="form-item member-add">
      <m3e-button variant="outlined" size="extra-small" @click="ctx.addCollabMember">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
        添加成员
      </m3e-button>
    </m3e-list-item>

    <m3e-list-item v-if="ctx.collabError" class="form-item">
      <div class="inline-error" role="alert">
        <span class="material-symbols-rounded" aria-hidden="true">error</span>
        <span>{{ ctx.collabError }}</span>
      </div>
    </m3e-list-item>
  </m3e-list>
</template>

<style scoped>
.member-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.member-controls {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.member-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.member-add {
  padding-top: 0;
}
</style>
