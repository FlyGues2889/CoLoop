<script setup>
import { ref, computed, watch, onMounted, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import M3PageHeader from "./m3/M3PageHeader.vue";
import M3Button from "./m3/M3Button.vue";
import M3Card from "./m3/M3Card.vue";
import M3Pill from "./m3/M3Pill.vue";
import M3SectionLabel from "./m3/M3SectionLabel.vue";
import M3LoadingOverlay from "./m3/M3LoadingOverlay.vue";
import { showError } from "../composables/useSnackbar.js";

defineProps({ embedded: { type: Boolean, default: false } });
const proj = inject("project");
const go = inject("go", () => {});

const agents = ref([]);
const stats = ref({ allow: 0, deny: 0, total: 0 });
const pinfo = ref(null);
const loading = ref(false);
const inited = ref("");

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
      text: "引擎层注入，全类别 ask",
      cls: "ok",
      tag: "已生效",
      extra: "",
    },
    {
      lv: "L2",
      title: "权限裁决",
      text: "仅 allow_once",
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

async function loadPolicy(r) {
  pinfo.value = null;
  if (!r) return;
  try {
    pinfo.value = await invoke("policy_info", { root: r });
  } catch (_) {}
}

async function load() {
  loading.value = true;
  try {
    const [ag, st] = await Promise.all([invoke("list_agents"), invoke("audit_stats")]);
    agents.value = ag;
    stats.value = st;
    await loadPolicy(proj.root);
  } catch (e) {
    showError(e);
  } finally {
    loading.value = false;
  }
}

async function initPolicy() {
  if (!proj.root) return;
  try {
    const p = await invoke("policy_init", { root: proj.root });
    inited.value = `已生成 ${p}`;
    await loadPolicy(proj.root);
  } catch (e) {
    showError(e);
  }
}

watch(() => proj.root, (r) => loadPolicy(r));
onMounted(load);
</script>

<template>
  <div :class="embedded ? 'sec-embed' : 'page sec-page'">
    <M3LoadingOverlay :show="loading" label="正在加载安全信息…" />
    <M3PageHeader v-if="!embedded" title="安全">
      <template #actions>
        <M3Button variant="tonal" icon="refresh" :loading="loading" @click="load">
          {{ loading ? "刷新中" : "刷新" }}
        </M3Button>
      </template>
    </M3PageHeader>

    <!-- 防线 -->
    <M3SectionLabel>
      防线
      <template #trailing>
        <span class="tiny">{{ okCount }}/{{ agents.length || 3 }} 通过自检</span>
      </template>
    </M3SectionLabel>
    <M3Card class="layer-panel" pad="10px">
      <div v-for="l in layers" :key="l.lv" class="layer">
        <span class="lv" :class="l.cls">{{ l.lv }}</span>
        <div class="grow">
          <div class="lhead">
            <b class="ltitle">{{ l.title }}</b>
            <M3Pill :tone="l.cls">{{ l.tag }}</M3Pill>
            <span v-if="l.extra" class="tiny">{{
              l.lv === "L0" ? l.extra.replace(/ 通过$/, "") + " 通过" : l.extra
            }}</span>
          </div>
          <p class="ltext">{{ l.text }}</p>
        </div>
      </div>
    </M3Card>

    <!-- 策略 -->
    <M3SectionLabel>
      策略
      <template #trailing>
        <span v-if="pinfo" class="tiny">{{ pinfo.source === "project" ? "项目文件" : "内置默认" }}</span>
      </template>
    </M3SectionLabel>
    <M3Card v-if="pinfo" class="pol">
      <div class="row" style="flex-wrap: wrap">
        <span class="mono ppath grow">{{ pinfo.path }}</span>
        <M3Button v-if="!pinfo.exists" variant="tonal" size="sm" icon="description" @click="initPolicy">
          生成策略模板
        </M3Button>
      </div>
      <p v-if="inited" class="flash" style="margin: 0">{{ inited }}</p>
      <p class="tiny" style="margin: 0">默认{{ actionLabel(pinfo.policy.default) }} · 先命中先生效</p>
      <div class="rules">
        <div v-for="(r, i) in pinfo.policy.rules" :key="i" class="rule">
          <M3Pill :tone="actionCls(r.action)">{{ actionLabel(r.action) }}</M3Pill>
          <span class="rtool mono">{{ r.tool || "任意" }}</span>
          <span class="rtarget mono">{{ r.path || r.command || "任意" }}</span>
        </div>
      </div>
    </M3Card>
    <p v-else class="quiet">选择项目后显示其策略</p>
  </div>
</template>

<style scoped>
.sec-page {
  max-width: 920px;
}

.sec-embed {
  position: relative;
}

.layer-panel {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.layer {
  display: flex;
  gap: 12px;
  padding: 12px 12px;
  border-radius: var(--r-lg);
  transition: background var(--dur-effects) var(--ease-effects);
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
  font-weight: 600;
}

.ltext {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--on-surface-variant);
}

.pol {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.ppath {
  font-size: 12px;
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
  background: var(--surface-container-lowest);
  font-size: 12.5px;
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
</style>
