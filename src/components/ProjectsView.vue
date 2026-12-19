<script setup>
import { ref, computed, watch, inject, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import AgentLogo from "./AgentLogo.vue";
import AppDialog from "./AppDialog.vue";
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import LoadingOverlay from "./LoadingOverlay.vue";
import PageFab from "./PageFab.vue";
import { showError } from "../composables/useSnackbar.js";
import { useNow, ago, fullTime, syncNow } from "../composables/useClock.js";
import { entryOf, scanProject } from "../composables/useProjectScan.js";



const proj = inject("project");
const go = inject("go", () => {});
const openTask = inject("openTask", () => go("tasks"));

useNow();

const info = ref(null);
const tasks = ref([]);
const busy = ref(false); // 只有第一次扫描（没有缓存）才盖全屏遮罩
const refreshing = ref(false); // 手动扫描：按钮转圈，页面不打断
const adding = ref(false);
const detail = ref(null); // 弹窗中展示的板块

/* 布局块：先排文件夹（多板块分组），再排文件（独立板块），同类按字母顺序 */
const blocks = computed(() => {
  const out = [];
  const singles = [];
  for (const g of tree.value) {
    if (g.single) {
      singles.push(g.kids[0]);
    } else {
      out.push({ type: "group", key: g.key, name: g.name, tint: g.tint, kids: g.kids });
    }
  }
  singles.sort((a, b) => cmpName(a.label, b.label));
  if (singles.length) out.push({ type: "singles", kids: singles });
  return out;
});

/* 颜色全部取自主题角色：Agent 身份色 / 语言构成色阶（各自独立图例） */
const GROUP_TINTS = [
  "var(--grp-1)",
  "var(--grp-2)",
  "var(--grp-3)",
  "var(--grp-4)",
  "var(--grp-5)",
  "var(--grp-6)",
  "var(--grp-7)",
];
const AGENTS = {
  opencode: { name: "OpenCode" },
  workbuddy: { name: "WorkBuddy" },
  dsh: { name: "DSH" },
  doubao: { name: "豆包" },
};

function agentOf(id) {
  return AGENTS[id] || { name: id || "未知" };
}

const STATUS_LABELS = {
  draft: "草稿",
  awaiting_approval: "待审批",
  running: "执行中",
  review: "待审查",
  merged: "已合并",
  completed: "已完成",
  terminated: "已终止",
  failed: "失败",
};

function statusLabel(s) {
  return STATUS_LABELS[s] || s || "未知";
}

/* 语言构成：按全项目字节数汇总取前 6，颜色按排名映射到主题色阶，图例与卡片色条同源 */
const langRank = computed(() => {
  const agg = {};
  for (const s of info.value?.sectors || []) {
    for (const l of s.langs || []) agg[l.name] = (agg[l.name] || 0) + (l.bytes || 0);
  }
  return Object.entries(agg)
    .sort((a, b) => b[1] - a[1])
    .slice(0, 6)
    .map(([name]) => name);
});

function colorFor(name) {
  const i = langRank.value.indexOf(name);
  return `var(--lang-${i < 0 ? 6 : i + 1})`;
}

/* 任务 → 板块：一个任务可能同时属于多个板块（多选），此前只认单个 sector 导致地图不同步 */
function taskSectorIds(t) {
  if (t.sectors && t.sectors.length) return t.sectors;
  return t.sector ? [t.sector] : [];
}

function relInDir(file, dir) {
  const f = String(file || "").replace(/\\/g, "/").replace(/^\.\//, "");
  if (!f) return false;
  if (dir === ".") return !f.includes("/");
  return f === dir || f.startsWith(dir + "/");
}

/* 任务实际经手的板块集合：显式板块 + 待审批提案板块 + 分支/改动文件命中的板块；
   不限定板块的整项目任务在活跃状态下覆盖所有板块，保证任何状态的板块都能看到经手 AI。 */
const ACTIVE_SECTOR_STATUS = new Set(["running", "awaiting_approval", "review", "failed"]);
const sectorIdsByTask = computed(() => {
  const sectors = info.value?.sectors || [];
  const map = {};
  for (const t of tasks.value) {
    if (!t.agent) continue;
    if (t.status === "draft" && !t.branch && !t.session_id) continue;
    const set = new Set();
    const explicit = taskSectorIds(t);
    for (const sid of explicit) set.add(sid);
    if (t.status === "awaiting_approval" && t.proposal?.sectors?.length) {
      for (const sid of t.proposal.sectors) set.add(sid);
    }
    for (const s of sectors) {
      if (t.branch && (s.tasks || []).some((x) => x.branch === t.branch)) set.add(s.id);
      if ((t.changed_files || []).some((f) => relInDir(f, s.dir))) set.add(s.id);
    }
    if (!explicit.length && !set.size && ACTIVE_SECTOR_STATUS.has(t.status)) {
      for (const s of sectors) set.add(s.id);
    }
    if (set.size) map[t.id] = set;
  }
  return map;
});

/* 每个板块上的任务（草稿之外），用于推断板块状态 */
const sectorTasks = computed(() => {
  const m = {};
  for (const t of tasks.value) {
    if (t.status === "draft" && !t.branch && !t.session_id) continue;
    const ids = sectorIdsByTask.value[t.id];
    if (!ids) continue;
    for (const sid of ids) {
      if (!m[sid]) m[sid] = [];
      m[sid].push(t);
    }
  }
  return m;
});

/* 哪些 AI 经手过哪些板块：任何状态（执行中 / 待审批 / 待审查 / 失败 / 已合并 / 已完成…）都显示。
   active = 当前有执行中的任务（地图上实色显示）；past = 经手过但当前未运行（低透明度显示）。 */
const sectorAgents = computed(() => {
  const m = {};
  for (const t of tasks.value) {
    if (!t.agent) continue;
    if (t.status === "draft" && !t.branch && !t.session_id) continue;
    const ids = sectorIdsByTask.value[t.id];
    if (!ids) continue;
    const active = t.status === "running";
    for (const sid of ids) {
      if (!m[sid]) m[sid] = [];
      let entry = m[sid].find((x) => x.agent === t.agent);
      if (!entry) {
        entry = { agent: t.agent, active: false, tasks: 0, running: 0 };
        m[sid].push(entry);
      }
      entry.tasks += 1;
      if (active) {
        entry.active = true;
        entry.running += 1;
      }
    }
  }
  for (const sid of Object.keys(m)) {
    m[sid].sort((a, b) => Number(b.active) - Number(a.active) || b.running - a.running);
  }
  return m;
});

/* 板块状态优先级：执行中 > 待审批 > 待审查 > 失败 > 未提交改动 > 任务分支 */
function sectorState(s) {
  const list = sectorTasks.value[s.id] || [];
  const has = (st) => list.some((t) => t.status === st);
  if (has("running")) {
    return { cls: "busy", icon: "progress_activity", fill: true, spin: true, label: "执行中" };
  }
  if (has("awaiting_approval")) {
    return { cls: "wait", icon: "fact_check", label: "待审批" };
  }
  if (has("review")) {
    return { cls: "review", icon: "rate_review", label: "待审查" };
  }
  if (has("failed")) {
    return { cls: "failed", icon: "error", label: "有任务失败" };
  }
  if (s.dirty.length) {
    return { cls: "dirty", icon: "edit_note", label: "未提交改动" };
  }
  if (s.tasks.length) {
    return { cls: "busy", icon: "call_split", label: "任务分支进行中" };
  }
  return null;
}

function cmpName(a, b) {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
}

/* 包含关系树：项目 ⊃ 分组（如 src、crates）⊃ 板块；单板块目录直接是板块。
   先文件夹（分组）后文件（独立板块），同类按字母顺序；根目录用 .\ 表示。 */
const tree = computed(() => {
  if (!info.value) return [];
  const gmap = new Map();
  for (const s of info.value.sectors) {
    const dir = s.dir === "." ? "root" : s.dir;
    const parts = dir === "root" ? [] : dir.split("/");
    const key = parts.length > 1 ? parts[0] : dir;
    const gname = dir === "root" ? ".\\" : parts.length > 1 ? parts[0] : s.name;
    if (!gmap.has(key)) gmap.set(key, { key, name: gname, sectors: [] });
    gmap.get(key).sectors.push(s);
  }
  const groups = [...gmap.values()].map((g) => {
    const kids = g.sectors
      .slice()
      .sort((a, b) => {
        const al = a.dir === g.key ? 1 : 0; // 容器直属文件排在组内最后
        const bl = b.dir === g.key ? 1 : 0;
        return al - bl || cmpName(a.dir, b.dir);
      })
      .map((s) => ({
        s,
        label:
          s.dir === "."
            ? ".\\"
            : s.name === g.name && g.sectors.length > 1
            ? "直属"
            : s.name,
        agents: sectorAgents.value[s.id] || [],
      }));
    return { ...g, kids, single: g.sectors.length === 1 };
  });
  groups.sort((a, b) => {
    const af = a.single ? 1 : 0;
    const bf = b.single ? 1 : 0;
    if (af !== bf) return af - bf;
    const an = a.single ? a.kids[0].label : a.name;
    const bn = b.single ? b.kids[0].label : b.name;
    return cmpName(an, bn);
  });
  return groups.map((g, gi) => ({
    ...g,
    tint: GROUP_TINTS[gi % GROUP_TINTS.length],
  }));
});

const detailAgents = computed(() => (detail.value ? sectorAgents.value[detail.value.id] || [] : []));

function pct(l) {
  return Math.max(3, Math.round((l.share || 0) * 100)) + "%";
}

function secStyle(s) {
  const w = 128 + Math.min(56, Math.sqrt(s.files || 0) * 7);
  return { width: Math.round(w) + "px" };
}

function size(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}

/* 扫描结果落到页面：数据回来就替换，弹窗里的板块跟着换成新对象 */
function applySnap(snap) {
  if (!snap) return;
  if (snap.info) info.value = snap.info;
  if (snap.tasks) tasks.value = snap.tasks;
  if (detail.value) {
    const fresh = info.value?.sectors?.find((s) => s.id === detail.value.id);
    if (fresh) detail.value = fresh;
  }
  syncNow();
}

async function scan({ manual = false } = {}) {
  const r = proj.root;
  if (!r) return;
  const cached = entryOf(r);
  if (cached) applySnap(cached); // 以前扫过：先铺页面，再静默重扫
  if (manual) refreshing.value = true;
  else if (!info.value) busy.value = true;
  try {
    applySnap(await scanProject(r));
  } catch (e) {
    showError(e);
  } finally {
    busy.value = false;
    refreshing.value = false;
  }
}

async function addFirst() {
  if (adding.value) return;
  adding.value = true;
  try {
    const path = await invoke("pick_project_folder");
    if (!path) return;
    await proj.add(path);
  } catch (e) {
    showError(e);
  } finally {
    adding.value = false;
  }
}

function onKey(e) {
  if (e.key === "Escape") detail.value = null;
}

/* 地图与任务状态同步：后台轮询由 App 统一驱动（useProjectScan），
   这里只负责在缓存更新时把新数据落到页面上 */
const detailTasks = computed(() =>
  detail.value ? sectorTasks.value[detail.value.id] || [] : []
);

watch(
  () => proj.root,
  (r) => {
    detail.value = null;
    const cached = entryOf(r);
    if (cached) applySnap(cached);
    else {
      info.value = null;
      tasks.value = [];
    }
    if (r) scan();
  },
  { immediate: true }
);

/* 后台静默扫描 / 其他页面的改动写回缓存时，页面跟着更新 */
watch(
  () => entryOf(proj.root),
  (snap) => {
    if (snap) applySnap(snap);
  }
);

onMounted(() => {
  window.addEventListener("keydown", onKey);
});
onUnmounted(() => {
  window.removeEventListener("keydown", onKey);
});

</script>

<template>
  <div class="page map-page">
    <LoadingOverlay :show="busy" label="正在扫描项目…" />
    <PageHeader title="地图" />

    <!-- 右下角 FAB：扫描项目 -->
    <PageFab v-if="proj.root">
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="refreshing"
        :aria-label="refreshing ? '正在扫描' : '扫描项目'"
        :title="refreshing ? '正在扫描' : '扫描项目'"
        @click="scan({ manual: true })"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: refreshing }"
          aria-hidden="true"
        >{{ refreshing ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <!-- 无项目 -->
    <EmptyState
      v-if="!proj.root"
      icon="folder_open"
      title="添加项目"
      sub="从本机选择一个文件夹作为项目，CoLoop 会扫描其中的代码结构"
      fill
    >
      <m3e-button variant="filled" :disabled="adding" @click="addFirst">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
        {{ adding ? "正在打开…" : "选择本机文件夹" }}
      </m3e-button>
    </EmptyState>

    <template v-else-if="info">
      <!-- 仓库 -->
      <m3e-card>
<div class="repo">
        <div class="repo-title">
          <span class="repo-name">{{ info.name }}</span>
          <StatusChip v-if="info.is_git" tone="accent" mono>{{ info.branch || "无分支" }}</StatusChip>
          <StatusChip v-if="info.dirty_total" tone="warn">{{ info.dirty_total }} 处未提交</StatusChip>
          <StatusChip tone="neutral">{{ info.total_files }} 文件 · {{ size(info.total_bytes) }}</StatusChip>
        </div>
        <div class="repo-path mono">{{ info.root }}</div>
        <div v-if="info.head_subject" class="repo-head">
          <span class="dot" aria-hidden="true"></span>
          <span class="head-subject">{{ info.head_subject }}</span>
          <span class="tiny" :title="fullTime(info.head_time)">
            {{ info.head_author }} · {{ ago(info.head_time) }}
          </span>
        </div>
      </div></m3e-card>

      <p v-if="info.note" class="note">{{ info.note }}</p>

      <!-- 嵌套圆角矩形项目地图 -->
      <SectionLabel title="板块" />

      <section
        class="atlas"
        :aria-label="`${info.name} 项目地图：项目包含分组，分组包含板块，点击板块查看详情`"
      >
        <div class="atlas-title">
          <b>{{ info.name }}</b>
          <span class="tiny">{{ info.sectors.length }} 板块</span>
        </div>

        <div class="atlas-blocks">
          <template v-for="(blk, bi) in blocks" :key="bi">
            <div
              v-if="blk.type === 'group'"
              class="grp"
              :style="{ background: `color-mix(in srgb, ${blk.tint} 10%, transparent)`, '--bi': bi }"
            >
              <span class="grp-name">{{ blk.name }}</span>
              <div class="grp-kids">
                <button
                  v-for="k in blk.kids"
                  :key="k.s.id"
                  class="sec"
                  :class="sectorState(k.s)?.cls || ''"
                  :style="secStyle(k.s)"
                  :aria-label="`${k.label} 板块，${k.s.files} 个文件`"
                  @click="detail = k.s"
                >
                  <span class="sec-top">
                    <span class="sec-name">{{ k.label }}</span>
                    <span
                      v-if="sectorState(k.s)"
                      class="sec-state"
                      :class="sectorState(k.s).cls"
                      role="img"
                      :title="sectorState(k.s).label"
                      :aria-label="sectorState(k.s).label"
                    >
                      <span
                        :class="[
                          sectorState(k.s).fill ? 'material-symbols-rounded-fill' : 'material-symbols-rounded',
                          { spin: sectorState(k.s).spin },
                        ]"
                        aria-hidden="true"
                      >{{ sectorState(k.s).icon }}</span>
                    </span>
                  </span>
                  <span class="sec-meta">{{ k.s.files }} 文件 · {{ size(k.s.bytes) }}</span>
                  <span class="sec-bar" aria-hidden="true">
                    <span
                      v-for="l in k.s.langs"
                      :key="l.name"
                      :style="{ width: pct(l), background: colorFor(l.name) }"
                    ></span>
                    <span v-if="!k.s.langs.length" class="sec-bar-empty"></span>
                  </span>
                  <span class="sec-agents" :class="{ empty: !k.agents.length }">
                    <template v-if="k.agents.length">
                      <AgentLogo
                        v-for="a in k.agents.slice(0, 4)"
                        :key="a.agent"
                        :agent="a.agent"
                        :size="18"
                        class="sec-agent"
                        :class="a.active ? 'active' : 'past'"
                        :title="`${agentOf(a.agent).name} · ${a.active ? '执行中' : '经手过'}`"
                      />
                    </template>
                  </span>
                </button>
              </div>
            </div>
            <div v-else class="solo-row" :style="{ '--bi': bi }">
              <button
                v-for="k in blk.kids"
                :key="k.s.id"
                class="sec"
                :class="sectorState(k.s)?.cls || ''"
                :style="secStyle(k.s)"
                :aria-label="`${k.label} 板块，${k.s.files} 个文件`"
                @click="detail = k.s"
              >
                <span class="sec-top">
                  <span class="sec-name">{{ k.label }}</span>
                  <span
                    v-if="sectorState(k.s)"
                    class="sec-state"
                    :class="sectorState(k.s).cls"
                    role="img"
                    :title="sectorState(k.s).label"
                    :aria-label="sectorState(k.s).label"
                  >
                    <span
                      :class="[
                        sectorState(k.s).fill ? 'material-symbols-rounded-fill' : 'material-symbols-rounded',
                        { spin: sectorState(k.s).spin },
                      ]"
                      aria-hidden="true"
                    >{{ sectorState(k.s).icon }}</span>
                  </span>
                </span>
                <span class="sec-meta">{{ k.s.files }} 文件 · {{ size(k.s.bytes) }}</span>
                <span class="sec-bar" aria-hidden="true">
                  <span
                    v-for="l in k.s.langs"
                    :key="l.name"
                    :style="{ width: pct(l), background: colorFor(l.name) }"
                  ></span>
                  <span v-if="!k.s.langs.length" class="sec-bar-empty"></span>
                </span>
                <span class="sec-agents" :class="{ empty: !k.agents.length }">
                  <template v-if="k.agents.length">
                    <AgentLogo
                      v-for="a in k.agents.slice(0, 4)"
                      :key="a.agent"
                      :agent="a.agent"
                      :size="18"
                      class="sec-agent"
                      :class="a.active ? 'active' : 'past'"
                      :title="`${agentOf(a.agent).name} · ${a.active ? '执行中' : '经手过'}`"
                    />
                  </template>
                </span>
              </button>
            </div>
          </template>
          <div v-if="langRank.length" class="legend-row">
            <span class="legend-items">
              <span v-for="ln in langRank" :key="ln" class="lg">
                <i :style="{ background: colorFor(ln) }"></i>{{ ln }}
              </span>
            </span>
          </div>
        </div>
      </section>

      <!-- 分支 -->
      <template v-if="info.is_git && info.branches.length">
        <SectionLabel title="分支">
          <template #trailing>
            <m3e-button variant="text" size="extra-small" @click="go('branches')">合并预检</m3e-button>
          </template>
        </SectionLabel>
        <m3e-card>
<div class="branches">
          <button v-for="b in info.branches" :key="b.name" class="brow" @click="go('branches')">
            <StatusChip
              :tone="
                b.name === info.branch
                  ? 'accent'
                  : b.name.startsWith('task/')
                  ? 'ok'
                  : 'neutral'
              "
            >
              {{
                b.name === info.branch
                  ? "当前"
                  : b.name.startsWith("task/")
                  ? "任务"
                  : "分支"
              }}
            </StatusChip>
            <span class="mono bname">{{ b.name }}</span>
            <span v-if="b.ahead" class="tiny">领先 {{ b.ahead }}</span>
            <span v-if="b.changed" class="tiny">改 {{ b.changed }} 文件</span>
            <span class="bsub grow">{{ b.subject || "无提交" }}</span>
            <span class="tiny" :title="fullTime(b.time)">{{ ago(b.time) }}</span>
          </button>
        </div></m3e-card>
      </template>
    </template>

    <EmptyState v-else title="正在扫描…" icon="manage_search" fill />

    <!-- 板块详情弹窗 -->
    <AppDialog
      :open="!!detail"
      dismissible
      max-width="540px"
      :aria-label="detail ? `${detail.dir === '.' ? '.\\' : detail.name} 板块详情` : ''"
      @close="detail = null"
    >
      <template #header>
        <div class="dlg-title">{{ detail ? (detail.dir === "." ? ".\\" : detail.name) : "" }}</div>
        <div class="dlg-sub">
          {{
            detail
              ? `${detail.dir === "." ? ".\\" : detail.dir + "/"} · ${detail.files} 文件 · ${size(detail.bytes)}`
              : ""
          }}
        </div>
      </template>

      <div v-if="detail" class="dlg-body">
        <div class="kv">
          <span class="k">绑定路径</span>
          <span class="v">
            <code v-for="p in detail.paths" :key="p" class="path-chip">{{ p }}</code>
          </span>
        </div>

        <div v-if="detailAgents.length" class="kv">
          <span class="k">经手 AI</span>
          <span class="v agents-row">
            <span
              v-for="a in detailAgents"
              :key="a.agent"
              class="ag-chip"
              :class="a.active ? 'active' : 'past'"
              :title="`${agentOf(a.agent).name} · ${a.active ? '执行中' : '经手过'}`"
            >
              <AgentLogo :agent="a.agent" :size="18" />
              {{ agentOf(a.agent).name }}
            </span>
          </span>
        </div>

        <div v-if="detailTasks.length" class="kv">
          <span class="k">任务</span>
          <span class="v agents-row">
            <button
              v-for="t in detailTasks"
              :key="t.id"
              type="button"
              class="ag-chip task-chip"
              :title="`在任务页打开：${t.title}`"
              @click="detail = null; openTask(t.id)"
            >
              <span class="material-symbols-rounded" aria-hidden="true">checklist</span>
              {{ t.title }}
              <span class="muted">{{ statusLabel(t.status) }}</span>
            </button>
          </span>
        </div>

        <div v-if="detail.langs.length" class="kv">
          <span class="k">构成</span>
          <span class="v langs">
            <span v-for="l in detail.langs" :key="l.name" class="lang">
              <i :style="{ background: colorFor(l.name) }"></i>
              {{ l.name }}
              <span class="muted">{{ Math.round(l.share * 100) }}%</span>
            </span>
          </span>
        </div>

        <div v-if="detail.dirty.length" class="kv">
          <span class="k">未提交</span>
          <ul class="files">
            <li v-for="f in detail.dirty" :key="f" class="mono">
              <span class="wdot" aria-hidden="true"></span>{{ f }}
            </li>
          </ul>
        </div>

        <div v-if="detail.tasks.length" class="kv">
          <span class="k">任务分支</span>
          <div class="tasks">
            <div v-for="t in detail.tasks" :key="t.branch" class="task">
              <div class="row">
                <span class="mono branch">{{ t.branch }}</span>
                <StatusChip tone="accent">领先 {{ t.ahead }}</StatusChip>
              </div>
              <div class="task-sub" :title="fullTime(t.time)">{{ t.subject }} · {{ ago(t.time) }}</div>
              <div v-for="f in t.files" :key="f" class="task-file mono">{{ f }}</div>
            </div>
          </div>
        </div>

        <p v-if="!detail.dirty.length && !detail.tasks.length && !detailAgents.length" class="quiet">
          无改动，无任务分支
        </p>
      </div>

      <template #actions>
        <m3e-button variant="tonal" @click="detail = null; go('tasks')">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">checklist</span>
          去任务
        </m3e-button>
        <m3e-button variant="filled" @click="detail = null">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">check</span>
          关闭
        </m3e-button>
      </template>
    </AppDialog>
  </div>
</template>

<style scoped>
/* 全局 .quiet 为 13px，这里统一回 M3E 字阶（Body medium 14/20） */
.quiet {
  font-size: 14px;
  line-height: 20px;
}

.map-page {
  max-width: 960px;
}

.repo {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.repo-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.repo-name {
  font-size: 24px;
  line-height: 32px;
  font-weight: 500;
  margin-right: 4px;
}

.repo-path {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  word-break: break-all;
  user-select: text;
}

.repo-head {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  line-height: 20px;
  min-width: 0;
}

.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--primary);
  flex: none;
}

.head-subject {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.repo-head .tiny {
  flex: none;
}

.note {
  margin: 12px 0 0;
  padding: 12px 16px;
  border-radius: var(--r-lg);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 14px;
  line-height: 20px;
}

/* ---- 图例：置于地图底部，分类换行显示 ---- */
.map-legend {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 12px;
  padding: 14px 18px;
  border-radius: var(--r-xl);
}

/* 图例不在文件夹分组内，左边距与文件夹内卡片一致 */
.legend-row {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding-left: 12px;
}

.legend-items {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 14px;
  flex: 1;
  min-width: 0;
  padding-top: 1px;
}

.legend-title {
  flex: none;
  font-size: 11px;
  line-height: 16px;
  font-weight: 600;
  letter-spacing: 0.04em;
  color: var(--on-surface-variant);
  padding: 0 8px;
  border-radius: var(--r-full);
  background: var(--surface-container-high);
}

.ag,
.lg {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.lg i {
  width: 10px;
  height: 10px;
  border-radius: 3px;
  display: inline-block;
  flex: none;
}

/* ---- 嵌套圆角矩形地图：项目 ⊃ 分组 ⊃ 板块 ---- */
.atlas {
  background: var(--surface-container);
  border-radius: var(--r-2xl);
  padding: 18px 20px 20px;
}

.atlas-title {
  display: flex;
  align-items: baseline;
  gap: 8px;
  margin-bottom: 12px;
  padding: 0 4px;
}

.atlas-title b {
  font-size: 16px;
  line-height: 24px;
  font-weight: 600;
}

.atlas-blocks {
  display: flex;
  flex-direction: column;
  gap: 12px;

  margin-left: 4px;
}

.atlas-blocks > * {
  animation: block-in 280ms var(--ease-spatial) both;
  animation-delay: calc(var(--bi, 0) * 26ms);
}

@keyframes block-in {
  from {
    opacity: 0;
    transform: translateY(6px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}

/* 未被包裹的独立板块：同一行内顶部对齐；左边距补齐到与文件夹内卡片一致 */
.solo-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 12px;
  padding-left: 12px;
}

.grp {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  padding: 12px;
  border-radius: 22px;
  min-width: 0;
}

.grp-name {
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
  padding: 0 4px;
}

.grp-kids {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: stretch;
}

.sec {
  display: flex;
  flex-direction: column;
  gap: 5px;
  height: 112px;
  padding: 10px 12px 9px;
  border: none;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  color: var(--on-surface);
  text-align: left;
  overflow: hidden;
  transition: background var(--dur-effects) var(--ease-effects),
    box-shadow var(--dur-effects) var(--ease-effects),
    transform var(--dur-spatial-fast) var(--ease-spatial-fast);
}

.sec:hover {
  background: var(--surface-container-high);
  transform: translateY(-1px);
}

.sec:active {
  background: color-mix(in srgb, var(--primary) 10%, var(--surface-container-high));
  transform: scale(0.98);
}

.sec.busy {
  box-shadow: inset 0 0 0 2px var(--tertiary);
}

.sec.dirty {
  box-shadow: inset 0 0 0 2px var(--warn);
}

.sec-top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 22px;
}

.sec-name {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 板块状态指示灯：放大为带图标的色块徽标，悬停有说明 */
.sec-state {
  width: 22px;
  height: 22px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-sm);
}

.sec-state .material-symbols-rounded,
.sec-state .material-symbols-rounded-fill {
  font-size: 18px;
}

.sec-state.busy {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.sec-state.dirty {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.sec-state.wait {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.sec-state.review {
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.sec-state.failed {
  background: var(--error-container);
  color: var(--on-error-container);
}

.sec-meta {
  font-size: 11px;
  line-height: 16px;
  color: var(--on-surface-variant);
  white-space: nowrap;
}

.sec-bar {
  display: flex;
  gap: 2px;
  height: 3px;
  border-radius: var(--r-full);
  overflow: hidden;
}

.sec-bar > span {
  display: block;
  height: 100%;
  flex: none;
  border-radius: var(--r-full);
}

.sec-bar-empty {
  flex: 1;
  background: var(--outline-variant);
  opacity: 0.5;
}

/* 底部 AI 徽标区固定高度：0 个、1 个、3 个平台徽标都不改变卡片高度与内容位置 */
.sec-agents {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  height: 20px;
  margin-top: auto;
  flex: none;
}

.sec-agents.empty {
  visibility: hidden;
}

.sec-agents .sec-agent {
  border-radius: 5px;
  transition: opacity var(--dur-effects) var(--ease-effects),
    box-shadow var(--dur-effects) var(--ease-effects);
}

/* 经手过但当前未运行：低透明度，退到背景 */
.sec-agents .sec-agent.past {
  opacity: 0.42;
}

.sec-agents .sec-agent.past:hover {
  opacity: 0.72;
}

/* 运行中的任务：实色 + 主题色描边，与经手过的区分开 */
.sec-agents .sec-agent.active {
  opacity: 1;
  box-shadow: 0 0 0 2px var(--surface-container-lowest), 0 0 0 3.5px var(--tertiary);
}

.sec-agent-names .ag-past {
  opacity: 0.55;
}

.sec-agent-names .ag-active {
  color: var(--on-surface);
  font-weight: 600;
}

.legend-note {
  opacity: 0.7;
}

.sec-agents .tiny {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  margin-left: 2px;
}

/* ---- 板块详情弹窗 ---- */
.kv {
  display: grid;
  grid-template-columns: 72px 1fr;
  gap: 10px;
  align-items: start;
}

.kv .k {
  font-size: 12px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.agents-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 12px;
  align-items: center;
}

.ag-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 14px;
  line-height: 20px;
}

.ag-chip.past {
  opacity: 0.55;
}

.ag-chip.active {
  font-weight: 600;
}

.path-chip {
  display: inline-block;
  padding: 3px 10px;
  margin: 0 6px 4px 0;
  border-radius: var(--r-sm);
  background: var(--surface-container-lowest);
  font-family: var(--mono);
  font-size: 12px;
  line-height: 16px;
  user-select: text;
}

.langs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 14px;
  font-size: 14px;
  line-height: 20px;
}

.lang {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.lang i {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  display: inline-block;
}

.files {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.files li {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  border-radius: var(--r-sm);
  background: var(--surface-container-lowest);
  font-size: 12px;
  line-height: 16px;
  user-select: text;
}

.wdot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--warn);
  flex: none;
}

.tasks {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.task {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.branch {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
  user-select: text;
}

.task-sub {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.task-file {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.branches {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.brow {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border: none;
  border-radius: var(--r-lg);
  background: transparent;
  color: var(--on-surface);
  font-size: 14px;
  line-height: 20px;
  text-align: left;
  min-width: 0;
  transition: background var(--dur-effects) var(--ease-effects);
}

.brow:hover {
  background: var(--surface-container-high);
}

.bname {
  font-size: 14px;
  line-height: 20px;
  font-weight: 600;
  flex: none;
  max-width: 200px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.bsub {
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

</style>

<style scoped>
/* m3e 元素接入后的补充样式 */
.repo {
  padding: 20px 22px;
}

.branches {
  padding: 10px;
}

.ag-chip .material-symbols-rounded {
  font-size: 16px;
}

.dlg-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
  padding: 2px 2px 4px;
}

.task-chip {
  padding: 4px 10px;
  margin: -4px 0;
  border: none;
  border-radius: var(--r-md);
  background: var(--surface-container-high);
  color: var(--on-surface);
  text-align: left;
  transition: background var(--dur-effects) var(--ease-effects);
}

.task-chip:hover {
  background: var(--surface-container-highest);
}

.task-chip .material-symbols-rounded {
  font-size: 16px;
  color: var(--on-surface-variant);
}

.spin {
  animation: map-spin 0.9s linear infinite;
}

@keyframes map-spin {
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
