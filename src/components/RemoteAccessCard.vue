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
  loading,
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
  toggleEnabled,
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
  <div v-if="loading" class="remote-skeleton" role="status" aria-busy="true" aria-label="远程设置加载中">
    <div class="sk-group">
      <m3e-skeleton animation="wave">
        <div class="sk-row sk-row-lg"></div>
      </m3e-skeleton>
    </div>
    <div class="sk-group">
      <m3e-skeleton animation="wave">
        <div v-for="n in 4" :key="`rs-${n}`" class="sk-row"></div>
      </m3e-skeleton>
    </div>
  </div>

  <div v-else class="remote-card">
    <!-- 总开关 -->
    <m3e-list variant="segmented" aria-label="远程接入总开关">
      <m3e-list-item>
        <span slot="leading" class="material-symbols-rounded" aria-hidden="true">lan</span>
        允许其他设备访问
        <label class="switch-line" slot="trailing">
          <m3e-switch :checked="formEnabled" :disabled="saving"
            @change="toggleEnabled($event.target.checked)"></m3e-switch>
        </label>
        <span slot="supporting-text" class="remote-note">
          开启后，其他设备可通过局域网或指定网卡 IP 的浏览器访问 CoLoop
        </span>
      </m3e-list-item>
    </m3e-list>

    <p v-if="cardError" class="inline-error remote-error" role="alert">
      <span class="material-symbols-rounded" aria-hidden="true">error</span>
      <span>{{ cardError }}</span>
    </p>

    <template v-if="formEnabled">
      <!-- 监听方式与端口 -->
      <m3e-list variant="segmented" aria-label="监听方式与端口">
        <m3e-list-item>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">router</span>
          监听方式
          <m3e-button slot="trailing" variant="tonal" size="small" :disabled="saving" @click="save">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
            {{ saving ? "保存中…" : "保存并应用" }}
          </m3e-button>
        </m3e-list-item>

        <m3e-list-item>
          <m3e-radio-group class="remote-radios" aria-label="监听方式" @change="formMode = $event.target.value">
            <label v-for="m in REMOTE_MODES" :key="m.value" class="remote-radio" :class="{ on: formMode === m.value }">
              <m3e-radio :value="m.value" :checked="formMode === m.value"></m3e-radio>
              <span>{{ m.label }}</span>
            </label>
          </m3e-radio-group>
        </m3e-list-item>

        <m3e-list-item v-if="formMode === 'specific'">
          <div class="remote-field-control">
            <m3e-dropdown v-if="config.lanIps.length" label="网卡 IP" hide-label hide-subscript="always" :value="formIp"
              @change="formIp = $event.target.value">
              <m3e-option v-for="n in config.lanIps" :key="n.ip" :value="n.ip">{{ n.name }} · {{ n.ip }}</m3e-option>
            </m3e-dropdown>
            <span v-else class="remote-note">未检测到可用局域网网卡 IP。</span>
          </div>
        </m3e-list-item>

        <m3e-list-item>
          端口号
          <span slot="supporting-text">端口 1–65535，默认 45871</span>
          <div class="remote-field-control" slot="trailing">
            <m3e-text-field label="端口" hide-label variant="filled" hide-subscript="never" autocomplete="off"
              inputmode="numeric" :value="formPort" @input="formPort = $event.target.value"></m3e-text-field>
          </div>
        </m3e-list-item>
      </m3e-list>

      <!-- 当前监听状态 -->
      <m3e-list variant="segmented" aria-label="当前监听状态">
        <m3e-list-item>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">monitoring</span>
          当前监听
          <span slot="supporting-text" class="remote-status">
            <span>方式：{{ remoteModeLabel[config.activeMode] || config.activeMode }}</span>
            <span v-if="config.activeBind" class="mono">地址：{{ config.activeBind }}</span>
          </span>
        </m3e-list-item>
        <template v-if="config.urls.length">
          <m3e-list-item v-for="u in config.urls" :key="u">
            <span class="remote-url-text">{{ u }}</span>
            <m3e-icon-button slot="trailing" variant="standard" size="small" aria-label="复制访问地址" title="复制访问地址"
              @click="copyText(u)">
              <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
            </m3e-icon-button>
          </m3e-list-item>
        </template>
        <m3e-list-item v-else>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">info</span>
          当前仅本机可访问，其他设备无法连接。
        </m3e-list-item>
      </m3e-list>

      <!-- 配对码 -->
      <m3e-list variant="segmented" aria-label="配对码">
        <m3e-list-item>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">key</span>
          配对码
          <m3e-button slot="trailing" variant="tonal" size="small" :disabled="!remoteActive || pairLoading"
            @click="startPair">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
            {{ pairLoading ? "生成中…" : "生成配对码" }}
          </m3e-button>
          <span slot="supporting-text">
            {{ remoteActive ? "一次性使用，5 分钟内有效" : "先保存并开启远程访问" }}
          </span>
        </m3e-list-item>
        <m3e-list-item v-if="pair">
          <div class="pair-code">{{ pairCodeDisplay }}</div>
          <span slot="supporting-text" class="remote-hint">
            {{ pairExpired ? "配对码已过期，可重新生成" : `剩余 ${pairRemaining}` }}
          </span>
        </m3e-list-item>
      </m3e-list>

      <!-- 已配对设备 -->
      <m3e-list variant="segmented" aria-label="已配对设备">
        <m3e-list-item>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">devices</span>
          已配对设备
          <m3e-button slot="trailing" variant="tonal" size="small" :disabled="devicesLoading" @click="loadDevices">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">refresh</span>
            刷新
          </m3e-button>
          <span slot="supporting-text">
            {{ devices.length ? `共 ${devices.length} 台` : "通过配对码接入的设备会列在这里" }}
          </span>
        </m3e-list-item>

        <m3e-list-item v-if="devicesLoading" class="device-skeleton-item">
          <div class="device-skeleton" role="status" aria-busy="true" aria-label="已配对设备加载中">
            <m3e-skeleton animation="wave">
              <div class="sk-row sk-row-sm"></div>
              <div class="sk-row sk-row-sm"></div>
            </m3e-skeleton>
          </div>
        </m3e-list-item>

        <template v-else-if="devices.length">
          <m3e-list-item v-for="d in devices" :key="d.id">
            <div class="device-title">
              <span class="device-name">{{ d.name || "未命名设备" }}</span>
              <span class="mono muted">{{ d.lastIp || "—" }}</span>
            </div>
            <span slot="supporting-text" class="device-meta">
              首次连接 {{ fmtTime(d.createdAt) }} · 最近连接 {{ fmtTime(d.lastSeenAt) }}
            </span>
            <m3e-button slot="trailing" variant="text" size="small" :disabled="!!revokingId" @click="openRevoke(d)">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
              移除
            </m3e-button>
          </m3e-list-item>
        </template>

        <m3e-list-item v-else>
          <EmptyState icon="devices" title="暂无已配对设备" sub="开启远程访问后，通过配对码接入的设备会列在这里" />
        </m3e-list-item>
      </m3e-list>
    </template>

    <Teleport to="body">
      <AppDialog :open="!!revokeTarget" alert dismissible max-width="440px" @close="revokeTarget = null">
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
.remote-card,
.remote-skeleton {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.remote-card>m3e-list {
  flex: none;
  overflow: visible;
}

.sk-group {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  border-radius: var(--r-xl);
  background: var(--surface-container-low);
}

.sk-row {
  height: 56px;
  border-radius: var(--r-lg);
}

.sk-row-lg {
  height: 76px;
}

.sk-row-sm {
  height: 44px;
}

.device-skeleton-item {
  --m3e-list-item-padding-block: 10px;
}

.device-skeleton {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
}

.switch-line {
  display: inline-flex;
  align-items: center;
}

.remote-error {
  padding: 0 4px;
}

.remote-radios {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin: 4px 0;
}

.remote-radio {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
}

.remote-field-control {
  max-width: 320px;
  margin-top: 1rem;
}

.remote-status {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 16px;
}

.remote-url-text {
  overflow-wrap: anywhere;
}

.remote-note {
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
}

.remote-hint {
  color: var(--on-surface-variant);
}

.pair-code {
  font-size: 2.4rem;
  line-height: 36px;
  font-weight: 700;
  letter-spacing: 0.05em;
}

.device-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  min-width: 0;
}

.device-name {
  font-weight: 500;
  overflow-wrap: anywhere;
}

.device-meta {
  color: var(--on-surface-variant);
}
</style>
