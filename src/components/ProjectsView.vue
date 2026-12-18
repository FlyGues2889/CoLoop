<script setup>
import { ref, computed, watch, inject, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import AgentLogo from "./AgentLogo.vue";
import ModalDialog from "./ModalDialog.vue";

const proj = inject("project");
const go = inject("go", () => {});

const info = ref(null);
const tasks = ref([]);
const input = ref("");
const busy = ref(false);
const adding = ref(false);
const error = ref("");
const detail = ref(null); // 弹窗中展示的板块

/* 布局块：字母序下，文件夹（多板块容器）各自成一行，未被包裹的独立板块在行内对齐 */
const blocks = computed(() => {
  const out = [];
  let pend = [];
  const flush = () => {
    if (pend.length) {
      out.push({ type: "singles", kids: pend });
      pend = [];
    }
  };
  for (const g of tree.value) {
    if (g.single) {
      pend.push(g.kids[0]);
    } else {
      flush();
      out.push({ type: "group", key: g.key, name: g.name, tint: g.tint, kids: g.kids });
    }
  }
  flush();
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

/* 哪些 AI 经手过哪些板块（任务归属板块 + 执行 Agent；草稿与尚未开工的提案不算）。
   active = 当前有执行中的任务（地图上实色显示）；past = 经手过但当前未运行（低透明度显示）。 */
const sectorAgents = computed(() => {
  const m = {};
  for (const t of tasks.value) {
    if (!t.agent) continue;
    if (t.status === "draft") continue;
    if (t.status === "awaiting_approval" && !t.branch && !t.session_id) continue;
    const active = t.status === "running";
    for (const sid of taskSectorIds(t)) {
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

/* 每个板块上的活跃任务（草稿之外），用于推断板块状态 */
const sectorTasks = computed(() => {
  const m = {};
  for (const t of tasks.value) {
    if (t.status === "draft") continue;
    for (const sid of taskSectorIds(t)) {
      if (!m[sid]) m[sid] = [];
      m[sid].push(t);
    }
  }
  return m;
});

/* 板块状态优先级：执行中 > 待审批 > 待审查 > 失败 > 未提交改动 > 任务分支 */
function sectorState(s) {
  const list = sectorTasks.value[s.id] || [];
  const has = (st) => list.some((t) => t.status === st);
  if (has("running")) {
    return { cls: "busy", icon: "progress_activity", fill: true, label: "执行中" };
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
    return { cls: "busy", icon: "progress_activity", fill: true, label: "任务分支进行中" };
  }
  return null;
}

function cmpName(a, b) {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
}

/* 包含关系树：项目 ⊃ 分组（如 src、crates）⊃ 板块；单板块目录直接是板块。
   分组与组内板块均按字母顺序排序（根目录排在最后）。 */
const tree = computed(() => {
  if (!info.value) return [];
  const gmap = new Map();
  for (const s of info.value.sectors) {
    const dir = s.dir === "." ? "root" : s.dir;
    const parts = dir === "root" ? [] : dir.split("/");
    const key = parts.length > 1 ? parts[0] : dir;
    const gname = parts.length > 1 ? parts[0] : s.name;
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
        label: s.name === g.name && g.sectors.length > 1 ? "直属" : s.name,
        agents: sectorAgents.value[s.id] || [],
      }));
    return { ...g, kids, single: g.sectors.length === 1 };
  });
  groups.sort((a, b) => {
    if (a.key === "root") return 1;
    if (b.key === "root") return -1;
    return cmpName(a.name, b.name);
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

function ago(ts) {
  if (!ts) return "";
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - ts);
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  if (diff < 86400 * 30) return `${Math.floor(diff / 86400)} 天前`;
  return new Date(ts * 1000).toLocaleDateString("zh-CN");
}

async function scan() {
  const r = proj.root;
  if (!r || busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    const res = await invoke("project_open", { root: r });
    info.value = res;
    tasks.value = await invoke("tasks_list", { root: r });
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
  }
}

async function addFirst() {
  if (!input.value.trim() || adding.value) return;
  adding.value = true;
  error.value = "";
  try {
    await proj.add(input.value);
    input.value = "";
  } catch (e) {
    error.value = String(e);
  } finally {
    adding.value = false;
  }
}

function onKey(e) {
  if (e.key === "Escape") detail.value = null;
}

/* 地图与任务状态同步：静默轮询任务列表，每 4 次再扫一遍仓库（脏文件/分支） */
const detailTasks = computed(() =>
  detail.value ? sectorTasks.value[detail.value.id] || [] : []
);
let timer = null;
let tick = 0;
async function refreshTasks() {
  const r = proj.root;
  if (!r || busy.value) return;
  try {
    tasks.value = await invoke("tasks_list", { root: r });
    if (detail.value) {
      const fresh = info.value?.sectors?.find((s) => s.id === detail.value.id);
      if (fresh) detail.value = fresh;
    }
  } catch (_) {}
  tick += 1;
  if (tick % 4 === 0) {
    try {
      info.value = await invoke("project_open", { root: r });
    } catch (_) {}
  }
}

watch(
  () => proj.root,
  (r) => {
    info.value = null;
    tasks.value = [];
    detail.value = null;
    if (r) scan();
  },
  { immediate: true }
);

onMounted(() => {
  window.addEventListener("keydown", onKey);
  timer = window.setInterval(refreshTasks, 5000);
  window.addEventListener("focus", refreshTasks);
});
onUnmounted(() => {
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("focus", refreshTasks);
  if (timer) window.clearInterval(timer);
});
</script>

<template>
  <div class="page map-page">
    <header class="page-head">
      <h1>地图</h1>
      <div v-if="proj.root" class="page-actions">
        <button class="btn btn-tonal" :disabled="busy" @click="scan">
          <span class="msr" :class="{ 'spin-icon': busy }" aria-hidden="true">refresh</span>
          {{ busy ? "扫描中" : "重新扫描" }}
        </button>
      </div>
    </header>

    <p v-if="error" class="err">{{ error }}</p>

    <!-- 无项目 -->
    <section v-if="!proj.root" class="empty-card">
      <p class="empty-title">添加项目</p>
      <form class="add-row" @submit.prevent="addFirst">
        <input
          v-model="input"
          class="input mono"
          placeholder="本地 Git 仓库路径"
          spellcheck="false"
          autocomplete="off"
        />
        <button class="btn btn-primary" type="submit" :disabled="!input.trim() || adding">
          <span class="msr" aria-hidden="true">add</span>
          {{ adding ? "打开中" : "添加项目" }}
        </button>
      </form>
    </section>

    <template v-else-if="info">
      <!-- 仓库 -->
      <section class="panel repo">
        <div class="repo-title">
          <span class="repo-name">{{ info.name }}</span>
          <span v-if="info.is_git" class="pill accent mono">{{ info.branch || "无分支" }}</span>
          <span v-if="info.dirty_total" class="pill warn">{{ info.dirty_total }} 处未提交</span>
          <span class="pill neutral">{{ info.total_files }} 文件 · {{ size(info.total_bytes) }}</span>
        </div>
        <div class="repo-path mono">{{ info.root }}</div>
        <div v-if="info.head_subject" class="repo-head">
          <span class="dot" aria-hidden="true"></span>
          <span class="head-subject">{{ info.head_subject }}</span>
          <span class="tiny">{{ info.head_author }} · {{ ago(info.head_time) }}</span>
        </div>
      </section>

      <p v-if="info.note" class="note">{{ info.note }}</p>

      <!-- 嵌套圆角矩形项目地图 -->
      <div class="group-label">
        <span>板块包含</span>
      </div>

      <section class="atlas" :aria-label="`${info.name} 项目地图：项目包含分组，分组包含板块，点击板块查看详情`">
        <div class="atlas-title">
          <b>{{ info.name }}</b>
          <span class="tiny">{{ info.sectors.length }} 板块</span>
        </div>

        <div class="atlas-blocks">
          <template v-for="(blk, bi) in blocks" :key="bi">
            <div
              v-if="blk.type === 'group'"
              class="grp"
              :style="{ background: `color-mix(in srgb, ${blk.tint} 10%, transparent)` }"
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
                      :class="sectorState(k.s).fill ? 'msr-fill' : 'msr'"
                      aria-hidden="true"
                    >{{ sectorState(k.s).icon }}</span>
                  </span>
                </span>
                <span class="sec-meta">
                  {{ k.s.files }} 文件 · {{ size(k.s.bytes) }}
                </span>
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
                    <span class="tiny sec-agent-names">
                      <template v-for="(a, ai) in k.agents.slice(0, 4)" :key="a.agent">
                        <span :class="a.active ? 'ag-active' : 'ag-past'">{{ agentOf(a.agent).name }}</span>
                        <span v-if="ai < Math.min(k.agents.length, 4) - 1" class="ag-sep"> · </span>
                      </template>
                    </span>
                  </template>
                </span>
              </button>
              </div>
            </div>
            <div v-else class="solo-row">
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
                      :class="sectorState(k.s).fill ? 'msr-fill' : 'msr'"
                      aria-hidden="true"
                    >{{ sectorState(k.s).icon }}</span>
                  </span>
                </span>
                <span class="sec-meta">
                  {{ k.s.files }} 文件 · {{ size(k.s.bytes) }}
                </span>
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
                    <span class="tiny sec-agent-names">
                      <template v-for="(a, ai) in k.agents.slice(0, 4)" :key="a.agent">
                        <span :class="a.active ? 'ag-active' : 'ag-past'">{{ agentOf(a.agent).name }}</span>
                        <span v-if="ai < Math.min(k.agents.length, 4) - 1" class="ag-sep"> · </span>
                      </template>
                    </span>
                  </template>
                </span>
              </button>
            </div>
          </template>
        </div>
      </section>

      <!-- 图例：移至底部，分类各占一行 -->
      <section class="map-legend" aria-label="图例">
        <div class="legend-row">
          <span class="legend-title">经手 AI</span>
          <span class="legend-items">
            <span v-for="(a, k) in AGENTS" :key="k" class="ag">
              <AgentLogo :agent="k" :size="18" />{{ a.name }}
            </span>
            <span class="lg legend-note">实色 = 执行中 · 低透明度 = 经手过</span>
          </span>
        </div>
        <div v-if="langRank.length" class="legend-row">
          <span class="legend-title">语言构成</span>
          <span class="legend-items">
            <span v-for="ln in langRank" :key="ln" class="lg">
              <i :style="{ background: colorFor(ln) }"></i>{{ ln }}
            </span>
          </span>
        </div>
        <div class="legend-row">
          <span class="legend-title">板块状态</span>
          <span class="legend-items">
            <span class="lg">
              <span class="sec-state busy" aria-hidden="true">
                <span class="msr-fill">progress_activity</span>
              </span>执行中
            </span>
            <span class="lg">
              <span class="sec-state wait" aria-hidden="true">
                <span class="msr">fact_check</span>
              </span>待审批
            </span>
            <span class="lg">
              <span class="sec-state review" aria-hidden="true">
                <span class="msr">rate_review</span>
              </span>待审查
            </span>
            <span class="lg">
              <span class="sec-state failed" aria-hidden="true">
                <span class="msr">error</span>
              </span>任务失败
            </span>
            <span class="lg">
              <span class="sec-state dirty" aria-hidden="true">
                <span class="msr">edit_note</span>
              </span>未提交改动
            </span>
          </span>
        </div>
      </section>

      <!-- 分支 -->
      <template v-if="info.is_git && info.branches.length">
        <div class="group-label">
          <span>分支</span>
          <button class="link" @click="go('branches')">合并与预检</button>
        </div>
        <section class="panel branches">
          <button v-for="b in info.branches" :key="b.name" class="brow" @click="go('branches')">
            <span
              class="pill"
              :class="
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
            </span>
            <span class="mono bname">{{ b.name }}</span>
            <span v-if="b.ahead" class="tiny">领先 {{ b.ahead }}</span>
            <span v-if="b.changed" class="tiny">改 {{ b.changed }} 文件</span>
            <span class="bsub grow">{{ b.subject || "无提交" }}</span>
            <span class="tiny">{{ ago(b.time) }}</span>
          </button>
        </section>
      </template>
    </template>

    <section v-else class="empty-card">
      <p class="empty-title">正在扫描…</p>
    </section>

    <!-- 板块详情弹窗 -->
    <Teleport to="body">
      <ModalDialog
        v-if="detail"
        :title="detail.name"
        :subtitle="`${detail.dir === '.' ? '根目录' : detail.dir + '/'} · ${detail.files} 文件 · ${size(detail.bytes)}`"
        :width="540"
        :aria-label="`${detail.name} 板块详情`"
        @close="detail = null"
      >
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
            <span v-for="t in detailTasks" :key="t.id" class="ag-chip">
              <span class="msr" aria-hidden="true">checklist</span>
              {{ t.title }}
              <span class="muted">{{ statusLabel(t.status) }}</span>
            </span>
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
                <span class="pill accent">领先 {{ t.ahead }}</span>
              </div>
              <div class="task-sub">{{ t.subject }} · {{ ago(t.time) }}</div>
              <div v-for="f in t.files" :key="f" class="task-file mono">{{ f }}</div>
            </div>
          </div>
        </div>

        <p v-if="!detail.dirty.length && !detail.tasks.length && !detailAgents.length" class="quiet">
          无改动，无任务分支
        </p>

        <template #foot>
          <button class="btn btn-tonal" @click="detail = null; go('tasks')">
            <span class="msr" aria-hidden="true">checklist</span>去任务
          </button>
          <button class="btn btn-primary" @click="detail = null">
            <span class="msr" aria-hidden="true">check</span>知道了
          </button>
        </template>
      </ModalDialog>
    </Teleport>
  </div>
</template>

<style scoped>
.map-page {
  max-width: 960px;
}

.add-row {
  display: flex;
  gap: 8px;
  max-width: 520px;
  margin: 18px auto 0;
}

.add-row .input {
  flex: 1;
  min-width: 0;
}

.repo {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 20px 22px;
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
  color: var(--on-surface-variant);
  word-break: break-all;
  user-select: text;
}

.repo-head {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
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
  font-size: 13px;
}

/* ---- 图例：置于地图底部，分类换行显示 ---- */
.map-legend {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 12px;
  padding: 14px 18px;
  border-radius: var(--r-xl);
  background: var(--surface-container);
}

.legend-row {
  display: flex;
  align-items: flex-start;
  gap: 12px;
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
  line-height: 18px;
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
  line-height: 18px;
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
}

/* 未被包裹的独立板块：同一行内顶部对齐 */
.solo-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: 12px;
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
    box-shadow var(--dur-effects) var(--ease-effects);
}

.sec:hover {
  background: var(--surface-container-high);
}

.sec:active {
  background: color-mix(in srgb, var(--primary) 10%, var(--surface-container-high));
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
  font-size: 13.5px;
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

.sec-state .msr,
.sec-state .msr-fill {
  font-size: 15px;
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

/* 执行中的板块：状态图标缓慢旋转，表明任务正在跑 */
.sec-state.busy .msr,
.sec-state.busy .msr-fill {
  animation: sec-spin 1.6s linear infinite;
}

@keyframes sec-spin {
  to {
    transform: rotate(360deg);
  }
}

.legend-items .sec-state {
  width: 20px;
  height: 20px;
}

.legend-items .sec-state .msr,
.legend-items .sec-state .msr-fill {
  font-size: 14px;
}

.sec-meta {
  font-size: 11.5px;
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
  line-height: 22px;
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
  font-size: 13px;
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
  user-select: text;
}

.langs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 14px;
  font-size: 13px;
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
  font-size: 13px;
  font-weight: 600;
  user-select: text;
}

.task-sub {
  font-size: 12px;
  color: var(--on-surface-variant);
}

.task-file {
  font-size: 12px;
  color: var(--on-surface-variant);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.link {
  border: none;
  background: transparent;
  padding: 4px 10px;
  border-radius: var(--r-full);
  color: var(--primary);
  font-size: 12px;
  font-weight: 600;
}

.link:hover {
  background: var(--surface-container-high);
}

.spin-icon {
  animation: spin 1s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}

.branches {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 10px;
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
  font-size: 13px;
  text-align: left;
  min-width: 0;
  transition: background var(--dur-effects) var(--ease-effects);
}

.brow:hover {
  background: var(--surface-container-high);
}

.bname {
  font-size: 13px;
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
