<script setup>
import { inject } from "vue";
import AppDialog from "../AppDialog.vue";
import { CONTRACT_CTX } from "./contractContext.js";

const ctx = inject(CONTRACT_CTX);
const {
  sectorOptions,
  selectableAgents,
  splitDdReady,
  splitFor,
  splitRows,
  splitting,
  submitSplit,
} = ctx;
</script>

<template>
<AppDialog
  :open="!!splitFor"
  dismissible
  width="760px"
  height="680px"
  aria-label="按契约拆分任务"
  @close="splitFor = null"
>
  <template #header>
    <h2 class="dlg-title">按契约拆分任务</h2>
    <div class="dlg-sub">
      {{ splitFor ? `《${splitFor.title}》v${splitFor.version} · 每条条款对应一个独立任务` : "" }}
    </div>
  </template>
  <div v-if="splitFor" class="task-form">
    <m3e-list variant="segmented" class="form-list">
      <m3e-list-item v-for="(r, i) in splitRows" :key="i" class="form-item split-row">
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">task</span>
        <h3 class="fl-title">{{ r.clause }} {{ r.title }}<span v-if="r.owner"> · {{ r.owner }}</span></h3>
        <div slot="supporting-text" class="fl-body">
          <input
            class="form-input"
            type="text"
            aria-label="子任务标题"
            placeholder="子任务标题"
            :value="r.taskTitle"
            @input="splitRows[i].taskTitle = $event.target.value"
          />
          <div class="split-selects">
            <m3e-dropdown
              label="执行 Agent"
              hide-label
              hide-subscript="always"
              :value="r.agent"
              @change="splitRows[i].agent = $event.target.value"
            >
              <template v-if="splitDdReady">
                <m3e-option v-for="a in selectableAgents" :key="a.id" :value="a.id">
                  {{ a.display }}
                </m3e-option>
              </template>
            </m3e-dropdown>
            <m3e-dropdown
              label="板块"
              hide-label
              hide-subscript="always"
              :value="r.sector"
              @change="splitRows[i].sector = $event.target.value"
            >
              <template v-if="splitDdReady">
                <m3e-option value="">不限</m3e-option>
                <m3e-option v-for="s in sectorOptions" :key="s.id" :value="s.id">
                  {{ s.name }}
                </m3e-option>
              </template>
            </m3e-dropdown>
          </div>
        </div>
      </m3e-list-item>
    </m3e-list>
  </div>
  <template #actions>
    <span class="grow"></span>
    <m3e-button variant="outlined" @click="splitFor = null">取消</m3e-button>
    <m3e-button variant="filled" :disabled="splitting" @click="submitSplit">
      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add_task</span>
      {{ splitting ? "创建中…" : "创建子任务" }}
    </m3e-button>
  </template>
</AppDialog>
</template>
