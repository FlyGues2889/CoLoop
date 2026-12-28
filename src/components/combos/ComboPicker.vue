<script setup>
import { computed, ref, watch } from "vue";
import { invoke } from "../../lib/tauri.js";
import { showError, showSnackbar } from "../../composables/useSnackbar.js";
import {
  normalizeCombo,
  comboAvailableMembers,
  comboMemberKey,
  dedupeComboError,
} from "../../lib/combos.js";

/* Agent 组合预设选择器：新建 / 编辑 / 拆分 / 继续会话 / 重新派发等所有执行配置入口复用。
   一键填入已存组合；也可把当前 Agent / 模型 / 思考强度保存为新组合，或删除已有组合。 */
const props = defineProps({
  root: { type: String, default: "" },
  agents: { type: Array, default: () => [] },
  /* 当前表单：{ agent, model, thoughtLevel }，由父级持有并双向绑定 */
  form: { type: Object, required: true },
  modelOptions: { type: Function, default: () => [] },
  thoughtOptions: { type: Function, default: () => [] },
  pickAgent: { type: Function, required: true },
  setModel: { type: Function, required: true },
  setThought: { type: Function, required: true },
  ensureModels: { type: Function, default: () => {} },
  /* 对比 / 接力成员模式：填入 membersTarget 成员列表，而不是单个表单 */
  multi: { type: Boolean, default: false },
  membersTarget: { type: Array, default: null },
});

const combos = ref([]);
const loading = ref(false);
const loadError = ref("");
const selectedId = ref("");
const saving = ref(false);
const savingName = ref("");
const saveOpen = ref(false);
const saveError = ref("");

/* 未选组合的内部标识：m3e-option 的 value 为空串会被判定为空选项，
   下拉触发框不再显示其文案，因此用非空哨兵值承载「未选」状态 */
const NONE_ID = "__none__";

const selectedCombo = computed(() => combos.value.find((c) => c.id === selectedId.value) || null);

async function load() {
  if (!props.root) return;
  loading.value = true;
  loadError.value = "";
  try {
    const res = await invoke("combo_list", { root: props.root });
    const list = Array.isArray(res) ? res : res?.combos || [];
    combos.value = list;
  } catch (e) {
    loadError.value = String(e?.message || e || "读取组合预设失败");
    combos.value = [];
  } finally {
    loading.value = false;
  }
}

watch(() => props.root, () => void load(), { immediate: true });

function membersOf(combo) {
  return comboAvailableMembers(combo, props.agents, props.modelOptions, props.thoughtOptions);
}

function memberSummary(m) {
  const parts = [m.agent];
  if (m.model) parts.push(m.model);
  if (m.thought_level) parts.push(m.thought_level);
  return parts.join(" · ");
}

function onSelect(id) {
  if (id === NONE_ID) {
    selectedId.value = "";
    return;
  }
  selectedId.value = id;
  const combo = combos.value.find((c) => c.id === id);
  if (!combo) return;
  const members = membersOf(combo);
  if (props.multi && Array.isArray(props.membersTarget)) {
    const avail = members.filter((m) => m.available);
    if (!avail.length) {
      showError(members[0]?.reason || "该组合当前不可用");
      return;
    }
    avail.forEach((m) => props.ensureModels(m.agent));
    props.membersTarget.splice(
      0,
      props.membersTarget.length,
      ...avail.map((m) => ({
        agent: m.agent,
        model: m.model || "",
        thoughtLevel: m.thought_level || "",
        thoughtConfigId: null,
      }))
    );
    return;
  }
  const first = members.find((m) => m.available);
  if (!first) {
    showError(members[0]?.reason || "该组合当前不可用");
    return;
  }
  props.ensureModels(first.agent);
  props.pickAgent(props.agents.find((a) => a.id === first.agent));
  props.setModel(first.model || "");
  props.setThought(first.thought_level || "");
}

function openSave() {
  saveOpen.value = true;
  saveError.value = "";
  savingName.value = "";
}

function currentMember() {
  return {
    agent: props.form.agent,
    model: props.form.model || null,
    thought_level: props.form.thoughtLevel || null,
  };
}

async function saveCurrent() {
  if (saving.value) return;
  const member = currentMember();
  const combo = normalizeCombo({ name: savingName.value, members: [member] });
  if (combo.errors.length) {
    saveError.value = combo.errors[0];
    return;
  }
  const dup = dedupeComboError(combos.value, combo);
  if (dup) {
    saveError.value = dup;
    return;
  }
  saving.value = true;
  saveError.value = "";
  try {
    const res = await invoke("combo_save", {
      root: props.root,
      combo: { name: combo.name, members: combo.members },
    });
    const saved = Array.isArray(res) ? res[0] : res;
    showSnackbar("已保存组合预设");
    await load();
    if (saved?.id) selectedId.value = saved.id;
    saveOpen.value = false;
  } catch (e) {
    showError(e);
  } finally {
    saving.value = false;
  }
}

async function removeSelected() {
  const combo = selectedCombo.value;
  if (!combo) return;
  try {
    await invoke("combo_delete", { root: props.root, id: combo.id });
    showSnackbar("已删除组合预设");
    combos.value = combos.value.filter((c) => c.id !== combo.id);
    if (selectedId.value === combo.id) selectedId.value = "";
  } catch (e) {
    showError(e);
  }
}

function memberKey(m) {
  return comboMemberKey(m);
}
</script>

<template>
  <m3e-list-item class="form-item combo-item" data-task-field="combo">
    <span slot="leading" class="material-symbols-rounded" aria-hidden="true">inventory_2</span>
    <h3 class="fl-title">Agent 组合预设</h3>
    <div slot="supporting-text" class="fl-body combo-body">
      <div v-if="loading" class="tiny quiet">读取组合预设…</div>
      <p v-else-if="loadError" class="inline-error" role="alert">
        <span class="material-symbols-rounded" aria-hidden="true">error</span>
        <span>{{ loadError }}</span>
      </p>
      <div v-else class="combo-row">
        <m3e-dropdown label="组合" hide-label hide-subscript="always" :value="selectedId || NONE_ID"
          @change="onSelect($event.target.value)">
          <m3e-option :value="NONE_ID">{{ combos.length ? "未保存的配置" : "暂无组合" }}</m3e-option>
          <m3e-option v-for="c in combos" :key="c.id" :value="c.id">
            {{ c.name }}
          </m3e-option>
        </m3e-dropdown>
        <m3e-button v-if="!multi" variant="text" size="extra-small" :disabled="!root" @click="openSave">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">bookmark_add</span>
          保存为组合
        </m3e-button>
        <m3e-button v-if="!multi && selectedCombo" variant="text" size="extra-small" tone="bad"
          @click="removeSelected">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
          删除
        </m3e-button>
      </div>

      <m3e-list v-if="selectedCombo" variant="segmented" class="combo-members" aria-label="组合成员">
        <m3e-list-item v-for="m in membersOf(selectedCombo)" :key="memberKey(m)">
          <span slot="leading" class="material-symbols-rounded combo-member-icon"
            :class="{ 'is-off': !m.available }" aria-hidden="true">{{ m.available ? "check_circle" : "error" }}</span>
          {{ memberSummary(m) }}
          <span v-if="!m.available" slot="supporting-text" class="fl-hint">{{ m.reason }}</span>
        </m3e-list-item>
      </m3e-list>

      <div v-if="saveOpen" class="combo-save">
        <input class="form-input combo-name" type="text" aria-label="组合名称" autocomplete="off"
          placeholder="组合名称（2–20 字）" :value="savingName"
          @input="savingName = $event.target.value; saveError = ''" @keyup.enter="saveCurrent" />
        <div class="row combo-save-actions">
          <m3e-button variant="text" size="extra-small" @click="saveOpen = false">取消</m3e-button>
          <m3e-button variant="filled" size="extra-small" :disabled="saving" @click="saveCurrent">
            <span v-if="saving" class="material-symbols-rounded spin" slot="icon" aria-hidden="true">progress_activity</span>
            保存
          </m3e-button>
        </div>
        <p v-if="saveError" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ saveError }}</span>
        </p>
      </div>
    </div>
  </m3e-list-item>
</template>

<style scoped>
.combo-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.combo-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.combo-members {
  flex: none;
  overflow: visible;
  margin: 0;
  --m3e-segmented-list-item-container-color: var(--surface-container);
}

.combo-member-icon.is-off {
  color: var(--error);
}

.combo-save {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.combo-name {
  max-width: 280px;
}

.combo-save-actions {
  gap: 8px;
}
</style>
