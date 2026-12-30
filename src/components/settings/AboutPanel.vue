<script setup>
/* 设置页「关于」分组：应用信息、本机更新与诊断包导出。 */
defineProps({
  isDesktop: { type: Boolean, default: false },
  appVersion: { type: String, default: "" },
  updateStage: { type: String, default: "idle" },
  updatePercent: { type: Number, default: null },
  updateStatusText: { type: String, default: "" },
  canInstallUpdate: { type: Boolean, default: false },
  diagBusy: { type: Boolean, default: false },
});

const emit = defineEmits(["update-action", "cancel-download", "export-diagnostics"]);
</script>

<template>
  <m3e-list variant="segmented" aria-label="关于应用">
    <m3e-list-item>
      <img slot="leading" src="/appIcon.svg" alt="" aria-hidden="true" />
      CoLoop
      <span slot="trailing">{{ appVersion ? `v${appVersion}` : "" }}</span>
      <span slot="supporting-text">本地优先的个人多 Agent 协作桌面端</span>
    </m3e-list-item>
    <m3e-list-item v-if="isDesktop">
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">system_update_alt</span>
      检查更新
      <div slot="supporting-text" class="update-sub">
        <div>{{ updateStatusText }}</div>
        <m3e-linear-progress-indicator
          v-if="updateStage === 'downloading' && updatePercent != null"
          :value="updatePercent"
          :max="100"
          aria-label="下载进度"
        ></m3e-linear-progress-indicator>
      </div>
      <m3e-button
        v-if="updateStage === 'downloading'"
        slot="trailing"
        variant="tonal"
        size="small"
        @click="emit('cancel-download')"
      >
        取消
      </m3e-button>
      <m3e-button
        v-else
        slot="trailing"
        :variant="canInstallUpdate ? 'filled' : 'tonal'"
        size="small"
        :disabled="updateStage === 'checking' || updateStage === 'preparing'"
        @click="emit('update-action')"
      >
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
          canInstallUpdate ? "system_update_alt" : "refresh"
        }}</span>
        {{ canInstallUpdate ? "立即更新" : "检查更新" }}
      </m3e-button>
    </m3e-list-item>
  </m3e-list>

  <m3e-list variant="segmented" aria-label="诊断与日志">
    <m3e-list-item>
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">bug_report</span>
      导出诊断包
      <span slot="supporting-text">版本、日志与最近失败记录（已脱敏）</span>
      <m3e-button
        slot="trailing"
        variant="tonal"
        size="small"
        :disabled="diagBusy"
        @click="emit('export-diagnostics')"
      >
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">download</span>
        {{ diagBusy ? "导出中…" : "导出" }}
      </m3e-button>
    </m3e-list-item>
  </m3e-list>
</template>

<style scoped>
m3e-list {
  flex: none;
  overflow: visible;
}

.update-sub {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
</style>
