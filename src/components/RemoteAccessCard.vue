<script setup>
import { onMounted, ref } from "vue";
import AppDialog from "./AppDialog.vue";
import EmptyState from "./EmptyState.vue";
import { useRemoteAccess, REMOTE_MODES } from "../composables/useRemoteAccess.js";

const {
  config,
  formEnabled,
  formMode,
  formIp,
  formPort,
  saving,
  cardError,
  remoteActive,
  remoteModeLabel,
  pair,
  pairLoading,
  pairExpired,
  pairRemaining,
  pairCodeDisplay,
  devices,
  devicesLoading,
  revokingId,
  load,
  save,
  startPair,
  loadDevices,
  revokeDevice,
  copyText,
  fmtTime,
} = useRemoteAccess();

const revokeTarget = ref(null);

onMounted(() => {
  load();
});

function openRevoke(device) {
  revokeTarget.value = device;
}

async function confirmRevoke() {
  const device = revokeTarget.value;
  revokeTarget.value = null;
  if (device) await revokeDevice(device);
}
</script>

<template>
  <div class="remote-card">
    <!-- 总开关 -->
    <m3e-list variant="segmented" aria-label="远程接入总开关">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">lan</span>
        允许其他设备访问
        <label class="switch-line" slot="trailing">
          <m3e-switch
            :checked="formEnabled"
            :disabled="saving"
            @change="formEnabled = $event.target.checked"
          ></m3e-switch>
        </label>
        <span slot="supporting-text">
          <p class="remote-note">
            开启后，其他设备可通过局域网或指定网卡 IP 的浏览器访问本机 CoLoop；不做公网中继，终端等本机敏感操作远程不可见。
          </p>
        </span>
      </m3e-list-item>
    </m3e-list>

    <!-- 监听方式与端口 -->
    <m3e-list variant="segmented" aria-label="监听方式与端口">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">router</span>
        监听方式
        <div slot="supporting-text">
          <m3e-radio-group
            class="remote-radios"
            aria-label="监听方式"
            @change="formMode = $event.target.value"
          >
            <label
              v-for="m in REMOTE_MODES"
              :key="m.value"
              class="remote-radio"
              :class="{ on: formMode === m.value }"
            >
              <m3e-radio :value="m.value" :checked="formMode === m.value"></m3e-radio>
              <span>{{ m.label }}</span>
            </label>
          </m3e-radio-group>

          <div v-if="formMode === 'specific'" class="control-row">
            <m3e-dropdown
              label="网卡 IP"
              hide-label
              hide-subscript="always"
              :value="formIp"
              @change="formIp = $event.target.value"
            >
              <m3e-option
                v-for="n in config.lanIps"
                :key="n.ip"
                :value="n.ip"
              >{{ n.name }} · {{ n.ip }}</m3e-option>
            </m3e-dropdown>
          </div>

          <div class="control-row">
            <m3e-number-field
              label="端口"
              hide-label
              variant="filled"
              hide-subscript="never"
              autocomplete="off"
              hint-text="端口 1–65535，默认 45871"
              :value="formPort"
              :min="1"
              :max="65535"
              @input="formPort = $event.target.value"
            ></m3e-number-field>
          </div>

          <div class="control-row save-row">
            <m3e-button variant="filled" size="small" :disabled="saving" @click="save">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
              {{ saving ? "保存中…" : "保存并应用" }}
            </m3e-button>
          </div>

          <p v-if="cardError" class="inline-error" role="alert">
            <span class="material-symbols-rounded" aria-hidden="true">error</span>
            <span>{{ cardError }}</span>
          </p>
        </div>
      </m3e-list-item>
    </m3e-list>

    <!-- 当前监听状态 -->
    <m3e-list variant="segmented" aria-label="当前监听状态">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">monitoring</span>
        当前监听
        <span slot="supporting-text">
          <div class="remote-status">
            <span>方式：{{ remoteModeLabel[config.activeMode] || config.activeMode }}</span>
            <span v-if="config.activeBind" class="mono">地址：{{ config.activeBind }}</span>
          </div>
          <div v-if="config.urls.length" class="remote-urls">
            <div v-for="u in config.urls" :key="u" class="remote-url-row">
              <span class="mono">{{ u }}</span>
              <m3e-icon-button
                variant="outlined"
                size="small"
                aria-label="复制访问地址"
                title="复制访问地址"
                @click="copyText(u)"
              >
                <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
              </m3e-icon-button>
            </div>
          </div>
          <p v-else class="remote-note">当前仅本机可访问，其他设备无法连接。</p>
        </span>
      </m3e-list-item>
    </m3e-list>

    <!-- 配对码 -->
    <m3e-list variant="segmented" aria-label="配对码">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">key</span>
        配对码
        <div slot="supporting-text">
          <div class="control-row">
            <m3e-button
              variant="tonal"
              size="small"
              :disabled="!remoteActive || pairLoading"
              @click="startPair"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">key</span>
              {{ pairLoading ? "生成中…" : "生成配对码" }}
            </m3e-button>
            <span v-if="!remoteActive" class="remote-hint">先保存并开启远程访问</span>
          </div>

          <div v-if="pair" class="pair-box">
            <div class="pair-code mono">{{ pairCodeDisplay }}</div>
            <div class="pair-meta">
              <span v-if="pairExpired" class="remote-hint">配对码已过期，可重新生成</span>
              <span v-else class="mono">剩余 {{ pairRemaining }}</span>
            </div>
            <div v-if="pair.urls.length" class="remote-urls">
              <div v-for="u in pair.urls" :key="u" class="remote-url-row">
                <span class="mono">{{ u }}</span>
                <m3e-icon-button
                  variant="outlined"
                  size="small"
                  aria-label="复制访问地址"
                  title="复制访问地址"
                  @click="copyText(u)"
                >
                  <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
                </m3e-icon-button>
              </div>
            </div>
            <p class="remote-note">一次性使用，5 分钟有效，连续输错 5 次作废。</p>
          </div>
        </div>
      </m3e-list-item>
    </m3e-list>

    <!-- 已配对设备 -->
    <m3e-list variant="segmented" aria-label="已配对设备">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">devices</span>
        已配对设备
        <m3e-button
          slot="trailing"
          variant="text"
          size="small"
          :disabled="devicesLoading"
          @click="loadDevices"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">refresh</span>
          刷新
        </m3e-button>
        <span slot="supporting-text">
          <div v-if="devices.length" class="remote-devices">
            <div v-for="d in devices" :key="d.id" class="remote-device">
              <div class="remote-device-main">
                <span class="remote-device-name">{{ d.name || "未命名设备" }}</span>
                <span class="mono muted">{{ d.lastIp || "—" }}</span>
              </div>
              <div class="remote-device-meta tiny">
                首次连接 {{ fmtTime(d.createdAt) }} · 最近连接 {{ fmtTime(d.lastSeenAt) }}
              </div>
              <m3e-button
                variant="text"
                size="small"
                :disabled="!!revokingId"
                @click="openRevoke(d)"
              >
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
                移除
              </m3e-button>
            </div>
          </div>
        </span>
      </m3e-list-item>
    </m3e-list>

    <EmptyState
      v-if="!devicesLoading && !devices.length"
      icon="devices"
      title="暂无已配对设备"
      sub="开启远程访问后，通过配对码接入的设备会列在这里"
    />

    <Teleport to="body">
      <AppDialog
        :open="!!revokeTarget"
        alert
        dismissible
        max-width="440px"
        @close="revokeTarget = null"
      >
        <template #header>
          <div class="dlg-title">移除设备</div>
          <div class="dlg-sub">{{ revokeTarget?.name || revokeTarget?.id }}</div>
        </template>
        <p class="remote-note">移除后该设备立即断开连接并失效，需要重新配对才能访问。</p>
        <template #actions>
          <m3e-button variant="text" :disabled="!!revokingId" @click="revokeTarget = null">取消</m3e-button>
          <m3e-button variant="filled" :disabled="!!revokingId" @click="confirmRevoke">
            {{ revokingId ? "移除中…" : "移除" }}
          </m3e-button>
        </template>
      </AppDialog>
    </Teleport>
  </div>
</template>

<style scoped>
.remote-card {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.remote-card > m3e-list {
  flex: none;
  overflow: visible;
}

.switch-line {
  display: inline-flex;
  align-items: center;
}

.control-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin: 8px 0 4px;
}

.save-row {
  margin-top: 4px;
}

.remote-radios {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  margin: 4px 0;
}

.remote-radio {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
}

.remote-status {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 16px;
  margin: 4px 0;
}

.remote-urls {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 6px 0;
}

.remote-url-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.remote-url-row .mono {
  overflow-wrap: anywhere;
}

.remote-note {
  margin: 4px 0;
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
}

.remote-hint {
  color: var(--on-surface-variant);
}

.pair-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 8px 0 4px;
  padding: 12px 14px;
  border-radius: var(--r-md);
  background: var(--surface-container-high);
}

.pair-code {
  font-size: 28px;
  line-height: 36px;
  font-weight: 600;
  letter-spacing: 0.12em;
}

.pair-meta {
  display: flex;
  align-items: center;
  gap: 8px;
}

.remote-devices {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 6px 0;
}

.remote-device {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  grid-template-areas:
    "main action"
    "meta action";
  gap: 2px 10px;
  align-items: center;
}

.remote-device-main {
  grid-area: main;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  min-width: 0;
}

.remote-device-name {
  font-weight: 500;
  overflow-wrap: anywhere;
}

.remote-device-meta {
  grid-area: meta;
  color: var(--on-surface-variant);
}

.remote-device > .m3e-button {
  grid-area: action;
}
</style>
