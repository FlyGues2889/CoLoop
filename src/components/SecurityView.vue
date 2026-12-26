<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import StatusChip from "./StatusChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
import { PERMISSION_PRESETS } from "../lib/presets.js";
import {
  CACHE_TTL,
  cacheKey,
  peekCached,
  cachedInvoke,
  invalidateCached,
  fetchListAgents,
  fetchPolicyInfo,
} from "../composables/useInvokeCache.js";

defineProps({ embedded: { type: Boolean, default: false } });
const proj = inject("project");

const agents = ref([]);
const stats = ref({ allow: 0, deny: 0, total: 0 });
const pinfo = ref(null);
const loading = ref(false);
const defaultPreset = ref("supervised");

/* 项目默认权限预设（存 memory.json 的 default_permission_preset） */
async function loadDefaultPreset() {
  if (!proj.root) {
    defaultPreset.value = "supervised";
    return;
  }
  try {
    const m = await invoke("memory_get", { root: proj.root });
    defaultPreset.value = (m && m.default_permission_preset) || "supervised";
  } catch {
    defaultPreset.value = "supervised";
  }
}

async function setDefaultPreset(preset) {
  if (!proj.root) return;
  try {
    await invoke("memory_save", { root: proj.root, patch: { default_permission_preset: preset } });
    defaultPreset.value = preset;
  } catch (e) {
    showError(e);
  }
}

const okCount = computed(() => agents.value.filter((a) => a.ok === true).length);

const layers = computed(() => {
  const s = stats.value;
  const ok = okCount.value;
  const total = agents.value.length || 3;
  return [
    {
      lv: "L0",
      title: "派发前探测",
      text: `权限回调 · 防篡改 · 绕过`,
      cls: ok > 0 ? "ok" : "warn",
      tag: ok > 0 ? "已生效" : "待自检",
      extra: `${ok}/${total} 通过`,
    },
    {
      lv: "L1",
      title: "平台策略",
      text: "引擎层注入，所有类别询问",
      cls: "ok",
      tag: "已生效",
      extra: "",
    },
    {
      lv: "L2",
      title: "权限裁决",
      text: "仅单次允许",
      cls: "ok",
      tag: "已生效",
      extra: `${s.total} 次 · 放行 ${s.allow} / 拒绝 ${s.deny}`,
    },
    {
      lv: "L3",
      title: "路径沙箱",
      text: "工作区为界，按板块收窄",
      cls: "ok",
      tag: "已生效",
      extra: "",
    },
    {
      lv: "L4",
      title: "审计",
      text: "裁决与事件写入本地 SQLite",
      cls: "ok",
      tag: "已生效",
      extra: "",
    },
    {
      lv: "L5",
      title: "进程隔离",
      text: "未启用",
      cls: "warn",
      tag: "未启用",
      extra: "",
    },
  ];
});

function actionCls(a) {
  if (a === "allow") return "ok";
  if (a === "deny") return "bad";
  return "warn";
}

function actionLabel(a) {
  if (a === "allow") return "放行";
  if (a === "deny") return "拒绝";
  return "询问";
}

function ruleIcon(a) {
  if (a === "allow") return "check_circle";
  if (a === "deny") return "block";
  return "help";
}

async function loadPolicy(r, { force = false } = {}) {
  if (!r) {
    pinfo.value = null;
    return;
  }
  try {
    pinfo.value = await fetchPolicyInfo(r, { force });
  } catch (_) {
    pinfo.value = null;
  }
}

/* 缓存里有新鲜数据就直接用；手动刷新传 force 才真正重查 */
function load({ force = false } = {}) {
  const forced = force === true;
  if (!forced) {
    const ag = peekCached(cacheKey.listAgents, CACHE_TTL.agents);
    const st = peekCached(cacheKey.auditStats, CACHE_TTL.auditStats);
    const pi = proj.root ? peekCached(cacheKey.policyInfo(proj.root), CACHE_TTL.policy) : null;
    if (ag !== undefined && st !== undefined && (!proj.root || pi !== undefined)) {
      agents.value = ag;
      stats.value = st;
      pinfo.value = pi ?? null;
      loading.value = false;
      return Promise.resolve();
    }
  }
  loading.value = true;
  return Promise.all([
    fetchListAgents({ force: forced }),
    cachedInvoke(cacheKey.auditStats, "audit_stats", undefined, {
      ttl: CACHE_TTL.auditStats,
      force: forced,
    }),
    proj.root ? fetchPolicyInfo(proj.root, { force: forced }) : Promise.resolve(null),
  ])
    .then(([ag, st, pi]) => {
      agents.value = ag;
      stats.value = st;
      pinfo.value = pi;
    })
    .catch(showError)
    .finally(() => {
      loading.value = false;
    });
}

function reload(force = true) {
  return load({ force });
}

async function initPolicy() {
  if (!proj.root) return;
  try {
    const p = await invoke("policy_init", { root: proj.root });
    showSnackbar(`已生成策略模板：${p}`);
    invalidateCached(cacheKey.policyInfo(proj.root));
    await loadPolicy(proj.root, { force: true });
  } catch (e) {
    showError(e);
  }
}

watch(() => proj.root, (r) => {
  loadPolicy(r);
  loadDefaultPreset();
});
onMounted(() => load());

defineExpose({ reload, loading });
</script>

<template>
  <div class="sec-embed">
    <PageSkeleton v-if="loading && !agents.length" variant="security" />

    <template v-else>
      <m3e-list variant="segmented" class="seg-list" aria-label="安全防线">
        <m3e-list-item v-for="l in layers" :key="l.lv">
          <span slot="leading" class="lv" :class="l.cls" aria-hidden="true">{{ l.lv }}</span>
          <span class="sec-title">{{ l.title }}</span>
          <StatusChip slot="trailing" :tone="l.cls">{{ l.tag }}</StatusChip>
          <span slot="supporting-text" class="sec-support">
            <span>{{ l.text }}</span>
            <span v-if="l.extra" class="sec-extra">{{ l.extra }}</span>
          </span>
        </m3e-list-item>
      </m3e-list>

      <m3e-list variant="segmented" class="seg-list" aria-label="默认权限预设">
        <m3e-list-item>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">verified_user</span>
          <span class="sec-title">默认权限预设</span>
          <span slot="supporting-text" class="sec-support">新建任务默认套用此预设，可在任务内单独调整</span>
        </m3e-list-item>
        <m3e-list-item v-for="p in PERMISSION_PRESETS" :key="p.id" class="preset-option"
          :selected="defaultPreset === p.id" @click="setDefaultPreset(p.id)">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">
            {{ defaultPreset === p.id ? "check_circle" : p.icon }}
          </span>
          <span class="sec-title">{{ p.label }}</span>
          <span slot="supporting-text" class="sec-support">{{ p.hint }}</span>
        </m3e-list-item>
        <m3e-list-item>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">info</span>
          <span slot="supporting-text" class="sec-support">项目策略里的拒绝规则与高危确认不会被预设越过。</span>
        </m3e-list-item>
      </m3e-list>

      <m3e-list variant="segmented" class="seg-list" aria-label="安全策略">
        <m3e-list-item v-if="pinfo">
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">policy</span>
          <span class="sec-title">策略文件</span>
          <StatusChip slot="trailing" tone="neutral">{{ pinfo.source === "project" ? "项目文件" : "内置默认" }}</StatusChip>
          <div slot="supporting-text" class="sec-support">
            <span class="mono sec-path">{{ pinfo.path }}</span>
            <div class="sec-actions">
              <span class="sec-extra">默认{{ actionLabel(pinfo.policy.default) }}</span>
              <m3e-button v-if="!pinfo.exists" variant="filled" size="extra-small" @click="initPolicy">
                <span class="material-symbols-rounded" slot="icon" aria-hidden="true">description</span>
                生成模板
              </m3e-button>
            </div>
          </div>
        </m3e-list-item>
        <m3e-list-item v-else>
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">policy</span>
          <span class="sec-title">安全策略</span>
          <span slot="supporting-text" class="sec-support">选择项目后显示其策略</span>
        </m3e-list-item>

        <m3e-list-item v-for="(r, i) in pinfo?.policy?.rules || []" :key="i">
          <span
            slot="leading"
            class="material-symbols-rounded rule-ic"
            :class="actionCls(r.action)"
            aria-hidden="true"
          >{{ ruleIcon(r.action) }}</span>
          <span class="mono sec-title">{{ r.tool || "任意" }}</span>
          <StatusChip slot="trailing" :tone="actionCls(r.action)">{{ actionLabel(r.action) }}</StatusChip>
          <span slot="supporting-text" class="mono sec-support">{{ r.path || r.command || "任意" }}</span>
        </m3e-list-item>
      </m3e-list>
    </template>
  </div>
</template>

<style scoped>
.sec-embed {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
  width: 100%;
}

/* 与设置页详情区一致的 segmented list 令牌 */
.seg-list {
  flex: none;
  overflow: visible;
  --m3e-segmented-list-item-container-color: var(--surface-container-low);
  --m3e-list-item-font-size: 14px;
  --m3e-list-item-line-height: 20px;
  --m3e-list-item-font-weight: 400;
}

.sec-title {
  min-width: 0;
  overflow-wrap: anywhere;
}

.lv {
  width: 34px;
  height: 26px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-sm);
  background: var(--ok-container);
  color: var(--on-ok-container);
  font-size: 12px;
  line-height: 16px;
  font-weight: 700;
}

.lv.warn {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.sec-support {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
  user-select: text;
}

.sec-extra {
  color: var(--on-surface-variant);
  font-variant-numeric: tabular-nums;
}

.sec-path {
  word-break: break-all;
}

.sec-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.rule-ic.ok {
  color: var(--ok);
}

.rule-ic.bad {
  color: var(--error);
}

.rule-ic.warn {
  color: var(--warn);
}
</style>