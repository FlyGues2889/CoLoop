<script setup>
/* 设置页「关于」分组：应用信息 + 本机更新检查 / 下载 / 重启。 */
defineProps({
  isDesktop: { type: Boolean, default: false },
  appVersion: { type: String, default: "" },
  updateStage: { type: String, default: "idle" },
  updatePercent: { type: Number, default: null },
  updateStatusText: { type: String, default: "" },
  canInstallUpdate: { type: Boolean, default: false },
});

const emit = defineEmits(["update-action", "cancel-download"]);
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
      <span slot="supporting-text">
        <div>{{ updateStatusText }}</div>
        <m3e-linear-progress-indicator
          v-if="updateStage === 'downloading' && updatePercent != null"
          :value="updatePercent"
          :max="100"
          aria-label="下载进度"
        ></m3e-linear-progress-indicator>
      </span>
      <m3e-button
        v-if="updateStage === 'downloading'"
        slot="trailing"
        variant="outlined"
        size="small"
        @click="emit('cancel-download')"
      >
        取消
      </m3e-button>
      <m3e-button
        v-else
        slot="trailing"
        :variant="canInstallUpdate ? 'filled' : 'outlined'"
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
</template>
