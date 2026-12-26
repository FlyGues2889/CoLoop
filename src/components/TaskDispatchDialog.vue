<script setup>
import { computed } from "vue";
import AppDialog from "./AppDialog.vue";
import MarkdownView from "./MarkdownView.vue";
import {
  agentDisplayName,
  canDispatchTask,
  contractOf,
  dispatchActionOf,
  dispatchBlockReason,
  dispatchSectorsText,
  isContractStale,
  taskRefs,
} from "../lib/taskRules.js";

/* 派发确认弹窗：任务页与协作组共用。
   是否可确认、阻塞原因、确认按钮文案都由任务当前状态推导，两处调用参数一致；
   点击确认 / 重新评估 / 取消只把事件抛给调用方，后端调用走 useTaskActions。 */
const props = defineProps({
  task: { type: Object, default: null },
  title: { type: String, default: "" },
  agents: { type: Array, default: () => [] },
  info: { type: Object, default: null },
  contracts: { type: Array, default: () => [] },
  unattendedIds: { type: Array, default: () => [] },
  busy: { type: Boolean, default: false },
});
const emit = defineEmits(["confirm", "repropose", "close"]);

const sectors = computed(() => props.info?.sectors || []);
const action = computed(() => dispatchActionOf(props.task));
const contract = computed(() => contractOf(props.contracts, props.task?.contract_id));
const contractStale = computed(() => isContractStale(props.task, props.contracts));
const blockReason = computed(() =>
  dispatchBlockReason(props.task, {
    agents: props.agents,
    contracts: props.contracts,
    busy: props.busy,
  })
);
const canConfirm = computed(() =>
  canDispatchTask(props.task, { agents: props.agents, busy: props.busy })
);
const showRepropose = computed(
  () => !!props.task && action.value.kind === "approve" && !!props.task.proposal
);
const sectorsText = computed(() => dispatchSectorsText(props.task, sectors.value));
const agentName = computed(() => (props.task ? agentDisplayName(props.agents, props.task.agent) : ""));
const unattended = computed(
  () => !!props.task && (props.unattendedIds || []).includes(props.task.id)
);
const refCount = computed(() => (props.task ? taskRefs(props.task).length : 0));
</script>

<template>
  <AppDialog
    class="task-ui"
    :open="!!task"
    alert
    dismissible
    max-width="560px"
    max-height="680px"
    @close="emit('close')"
  >
    <template #header>
      <div class="dlg-title">派发任务</div>
      <div class="dlg-sub">{{ task ? title : "" }}</div>
    </template>
    <div v-if="task" class="task-form">
      <m3e-list variant="segmented" class="form-list" aria-label="派发确认">
        <m3e-list-item class="form-item">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
          <h3 class="fl-title">Agent</h3>
          <div slot="supporting-text" class="fl-body">
            <span class="disp-val">
              {{ agentName }}
              <span v-if="task.model" class="muted"> · {{ task.model }}</span>
            </span>
          </div>
        </m3e-list-item>
        <m3e-list-item class="form-item">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">view_module</span>
          <h3 class="fl-title">板块</h3>
          <div slot="supporting-text" class="fl-body">
            <span class="disp-val">{{ sectorsText }}</span>
          </div>
        </m3e-list-item>
        <m3e-list-item class="form-item">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">verified_user</span>
          <h3 class="fl-title">权限</h3>
          <div slot="supporting-text" class="fl-body">
            <span class="disp-val">
              {{ unattended ? "无人值守 · 自动允许所有操作" : "执行中逐次询问" }}
            </span>
          </div>
        </m3e-list-item>
        <m3e-list-item v-if="contract" class="form-item">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">handshake</span>
          <h3 class="fl-title">协作契约</h3>
          <div slot="supporting-text" class="fl-body">
            <span class="disp-val">
              《{{ contract.title }}》v{{ contract.version }}
              <span v-if="task.contract_clause"> · 条款 {{ task.contract_clause }}</span>
            </span>
            <p v-if="contractStale" class="disp-block accept-err">
              <span class="material-symbols-rounded" aria-hidden="true">warning</span>
              契约已升版，本任务仍绑定旧版本，派发将被拒绝
            </p>
          </div>
        </m3e-list-item>
        <m3e-list-item class="form-item">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
          <h3 class="fl-title">说明</h3>
          <div slot="supporting-text" class="fl-body">
            <MarkdownView class="goal-prev" :source="task.goal" />
          </div>
        </m3e-list-item>
        <m3e-list-item v-if="task.acceptance && task.acceptance.length" class="form-item">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
          <h3 class="fl-title">验收</h3>
          <div slot="supporting-text" class="fl-body">
            <span class="disp-val">{{ task.acceptance.length }} 条</span>
          </div>
        </m3e-list-item>
        <m3e-list-item v-if="refCount" class="form-item">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">link</span>
          <h3 class="fl-title">引用</h3>
          <div slot="supporting-text" class="fl-body">
            <span class="disp-val">{{ refCount }} 个引用任务</span>
          </div>
        </m3e-list-item>
      </m3e-list>
      <p v-if="blockReason" class="disp-block disp-reason">
        <span class="material-symbols-rounded" aria-hidden="true">info</span>
        {{ blockReason }}
      </p>
    </div>
    <template #actions>
      <m3e-button variant="text" @click="emit('close')">
        <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
      </m3e-button>
      <m3e-button v-if="showRepropose" variant="outlined" :disabled="!canConfirm" @click="emit('repropose')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">autorenew</span>
        <m3e-dialog-action return-value="repropose">重新评估</m3e-dialog-action>
      </m3e-button>
      <m3e-button variant="filled" :disabled="!canConfirm" @click="emit('confirm')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
          action.icon }}</span>
        <m3e-dialog-action return-value="confirm">{{ action.confirmLabel }}</m3e-dialog-action>
      </m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped>
.disp-val {
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface);
  word-break: break-word;
  user-select: text;
}

.goal-prev {
  max-height: 132px;
  overflow-y: auto;
}

.disp-reason {
  margin: 12px 0 0;
}
</style>