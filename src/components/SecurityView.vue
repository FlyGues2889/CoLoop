<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import StatusChip from "./StatusChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import { showError, showSnackbar } from "../composables/useSnackbar.js";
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
const go = inject("go", () => {});

const agents = ref([]);
const stats = ref({ allow: 0, deny: 0, total: 0 });
const pinfo = ref(null);
const loading = ref(false);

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

function agentState(a) {
  if (!a.exists) return { cls: "neutral", text: "未安装" };
  if (a.ok === true) return { cls: "ok", text: "可控" };
  if (a.ok === false) return { cls: "bad", text: "未通过" };
  return { cls: "neutral", text: "未自检" };
}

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

watch(() => proj.root, (r) => loadPolicy(r));
onMounted(() => load());
</script>

<template>
  <component :is="embedded ? 'div' : 'm3e-content-pane'" :class="embedded ? 'sec-embed' : 'page sec-page'">
    <PageHeader v-if="!embedded" title="安全" />

    <PageFab v-if="!embedded">
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="loading"
        :aria-label="loading ? '刷新中' : '刷新安全信息'"
        :title="loading ? '刷新中' : '刷新安全信息'"
        @click="load({ force: true })"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: loading }"
          aria-hidden="true"
        >{{ loading ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <PageSkeleton v-if="loading && !agents.length" variant="security" />

    <template v-else>
    <!-- 防线 -->
    <SectionLabel title="防线">
      <template #trailing>
        <span class="tiny">{{ okCount }}/{{ agents.length || 3 }} 通过自检</span>
      </template>
    </SectionLabel>
    <m3e-card>
<div class="layer-panel">
      <div v-for="l in layers" :key="l.lv" class="layer">
        <span class="lv" :class="l.cls">{{ l.lv }}</span>
        <div class="grow">
          <div class="lhead">
            <b class="ltitle">{{ l.title }}</b>
            <StatusChip :tone="l.cls">{{ l.tag }}</StatusChip>
            <span v-if="l.extra" class="tiny">{{
              l.lv === "L0" ? l.extra.replace(/ 通过$/, "") + " 通过" : l.extra
            }}</span>
          </div>
          <p class="ltext">{{ l.text }}</p>
        </div>
      </div>
    </div></m3e-card>

    <!-- 策略 -->
    <SectionLabel title="策略">
      <template #trailing>
        <span v-if="pinfo" class="tiny">{{ pinfo.source === "project" ? "项目文件" : "内置默认" }}</span>
      </template>
    </SectionLabel>
    <m3e-card v-if="pinfo">
<div class="pol">
      <div class="row" style="flex-wrap: wrap">
        <span class="mono ppath grow">{{ pinfo.path }}</span>
        <m3e-button
          v-if="!pinfo.exists"
          variant="filled"
          size="extra-small"
          @click="initPolicy"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">description</span>
          生成模板
        </m3e-button>
      </div>
      <p class="tiny" style="margin: 0">默认{{ actionLabel(pinfo.policy.default) }}</p>
      <div class="rules">
        <div v-for="(r, i) in pinfo.policy.rules" :key="i" class="rule">
          <StatusChip :tone="actionCls(r.action)">{{ actionLabel(r.action) }}</StatusChip>
          <span class="rtool mono">{{ r.tool || "任意" }}</span>
          <span class="rtarget mono">{{ r.path || r.command || "任意" }}</span>
        </div>
      </div>
    </div></m3e-card>
    <p v-else class="quiet">选择项目后显示其策略</p>
    </template>
  </component>
</template>

<style scoped>
/* 全局 .quiet 为 13px，这里统一回 M3E 字阶（Body medium 14/20） */
.quiet {
  font-size: 14px;
  line-height: 20px;
}

.sec-page {
  max-width: 920px;
  padding-bottom: 96px;
}

.sec-embed {
  position: relative;
}

.layer-panel {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 10px;
}

.layer {
  display: flex;
  gap: 12px;
  padding: 12px;
  border-radius: var(--r-lg);
  transition: background var(--spring-effects);
}

.layer:hover {
  background: var(--surface-container-high);
}

.lv {
  width: 34px;
  height: 26px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-sm);
  background: var(--ok-container);
  color: var(--on-ok-container);
  font-size: 12px;
  line-height: 16px;
  font-weight: 700;
  margin-top: 1px;
}

.lv.warn {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.lhead {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 3px;
}

.ltitle {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
}

.ltext {
  margin: 0;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.pol {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px;
}

.ppath {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  word-break: break-all;
  user-select: text;
}

.rules {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.rule {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 12px;
  border-radius: var(--r-md);
  background: var(--well);
  font-size: 12px;
  line-height: 16px;
  min-width: 0;
}

.rtool {
  flex: none;
  min-width: 56px;
  font-weight: 600;
}

.rtarget {
  flex: 1;
  min-width: 0;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.spin {
  animation: sec-spin 0.9s linear infinite;
}

@keyframes sec-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>
