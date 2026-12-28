<script setup>
import { ref, computed, watch } from "vue";
import AgentLogo from "./AgentLogo.vue";
import AppDialog from "./AppDialog.vue";
import MarkdownView from "./MarkdownView.vue";
import StatusChip from "./StatusChip.vue";
import TaskBatchItem from "./tasks/TaskBatchItem.vue";
import TaskSelectCheckbox from "./tasks/TaskSelectCheckbox.vue";
import { ago, fullTime } from "../composables/useClock.js";
import { sectorDirs, sectorTimeline } from "../sectorInsights.js";

const props = defineProps({
  open: { type: Boolean, default: false },
  sector: { type: Object, default: null },
  label: { type: String, default: "" },
  agents: { type: Array, default: () => [] },
  tasks: { type: Array, default: () => [] },
  knowledge: { type: Array, default: () => [] },
  langRank: { type: Array, default: () => [] },
  statusLabel: { type: Function, default: (s) => s || "" },
  related: { type: Array, default: () => [] },
  /* 选择状态与命令中枢由项目地图页传入；缺省时降级为纯展示，不绑定选择与右键菜单 */
  selection: { type: Object, default: null },
  hub: { type: Object, default: null },
});

const emit = defineEmits([
  "close",
  "new-task",
  "open-task",
  "open-tasks",
  "open-activity",
  "open-knowledge",
  "zoom",
  "save-charter",
  "save-meta",
  "ignore",
  "restore",
]);

const AGENTS = { opencode: "OpenCode", workbuddy: "WorkBuddy", dsh: "DSH", doubao: "豆包" };
const agentName = (id) => AGENTS[id]?.name || AGENTS[id] || id || "未知";
function taskTitle(t) {
  const title = String(t?.title || "").trim();
  if (title && title !== "未命名任务") return title;
  return `${t?.category || "任务"}#${t?.id ?? ""}`;
}

/* ---- 任务行：选择语义 / 右键菜单（复用页面传入的 selection 与 hub） ---- */
function rowTasks() {
  return props.tasks || [];
}
function selectedTasks() {
  const ids = props.selection?.orderedSelectedIds || [];
  return ids.map((id) => rowTasks().find((x) => x.id === id)).filter(Boolean);
}
function onTaskClick(t, ev) {
  if (props.selection && props.hub && props.selection.handleClick(t.id, ev)) {
    ev.preventDefault?.();
    ev.stopPropagation?.();
    return;
  }
  emit("open-task", t.id);
}
function onTaskContext(t, ev) {
  if (!props.selection || !props.hub) return;
  if (props.selection.contextTarget(t.id) === "batch") props.hub.batchMenu(ev, selectedTasks());
  else props.hub.singleMenu(ev, t);
}
function onTaskKeydown(t, ev) {
  if (ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey)) {
    ev.preventDefault();
    ev.stopPropagation();
    onTaskContext(t, ev);
  }
}
function onHistoryContext(task, ev) {
  if (!props.hub) return;
  props.hub.compactMenu(ev, "running", task);
}
function onHistoryKeydown(task, ev) {
  if (ev.key === "ContextMenu" || (ev.key === "F10" && ev.shiftKey)) {
    ev.preventDefault();
    ev.stopPropagation();
    onHistoryContext(task, ev);
  }
}

const tab = ref("overview");
watch(
  () => props.sector?.id,
  () => {
    tab.value = "overview";
    resetCharter();
  }
);
watch(
  () => props.open,
  (v) => {
    if (v) {
      tab.value = "overview";
      resetCharter();
      resetMeta();
    }
  }
);

/* ---- 职责卡编辑 ---- */
const charter = ref({ desc: "", boundary: "", forbidden: "" });
function resetCharter() {
  charter.value = {
    desc: props.sector?.desc || "",
    boundary: props.sector?.boundary || "",
    forbidden: props.sector?.forbidden || "",
  };
}
function saveCharter() {
  emit("save-charter", { ...charter.value });
}

/* ---- 名称 / 图标 / 置顶 ---- */
const meta = ref({ name: "", icon: "", pinned: false });
function resetMeta() {
  meta.value = {
    name: props.sector?.name || "",
    icon: props.sector?.icon || "",
    pinned: !!props.sector?.pinned,
  };
}
function saveMeta() {
  emit("save-meta", { ...meta.value });
}

const dirText = computed(() => {
  const s = props.sector;
  if (!s) return "";
  return sectorDirs(s)
    .map((d) => (d === "." ? ".\\" : d + "/"))
    .join("  ");
});

const knowledgeCount = computed(() => (props.knowledge || []).length);
const pendingReview = computed(() => (props.knowledge || []).filter((k) => k.needs_review).length);

const timeline = computed(() =>
  sectorTimeline({
    tasks: props.tasks || [],
    sector: props.sector,
    knowledge: props.knowledge || [],
  })
);

function colorFor(name) {
  const i = (props.langRank || []).indexOf(name);
  return `var(--lang-${i < 0 ? 6 : i + 1})`;
}
function size(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}
</script>

<template>
  <AppDialog
    :open="open && !!sector"
    dismissible
    max-width="600px"
    :aria-label="sector ? `${label} 板块详情` : ''"
    @close="$emit('close')"
  >
    <template #header>
      <div class="dlg-title">
        <span v-if="sector?.icon" class="material-symbols-rounded title-icon" aria-hidden="true">{{ sector.icon }}</span>
        {{ sector ? label : "" }}
      </div>
      <div class="dlg-sub">
        {{ sector ? `${dirText} · ${sector.files} 文件 · ${size(sector.bytes)}` : "" }}
      </div>
    </template>

    <div v-if="sector" class="dlg-body">
      <m3e-tabs class="sect-tabs density-3" variant="primary" aria-label="板块详情分区">
        <m3e-tab
          v-for="t in [
            { id: 'overview', label: '概览' },
            { id: 'charter', label: '职责' },
            { id: 'history', label: `历史${timeline.length ? ' · ' + timeline.length : ''}` },
          ]"
          :key="t.id"
          :selected="tab === t.id"
          @click="tab = t.id"
        >{{ t.label }}</m3e-tab>
      </m3e-tabs>

      <!-- 概览 -->
      <template v-if="tab === 'overview'">
        <m3e-list variant="segmented">
          <m3e-list-item v-if="sector.desc">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">flag</span>
            职责
            <div slot="supporting-text" class="tab-block">
              <MarkdownView class="charter-text" :source="sector.desc" />
            </div>
          </m3e-list-item>

          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">folder_open</span>
            绑定路径
            <div slot="supporting-text" class="tab-block">
              <div class="path-list">
                <code v-for="p in sector.paths" :key="p" class="path-chip">{{ p }}</code>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="related.length">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">conversion_path</span>
            常一起改
            <div slot="supporting-text" class="tab-block">
              <div class="agents-row">
                <span v-for="r in related" :key="r.other" class="ag-chip rel-chip">
                  {{ r.otherName || r.other }}
                  <span class="muted">
                    <template v-if="r.count">同改 {{ r.count }} 次</template>
                    <template v-if="r.count && r.refs"> · </template>
                    <template v-if="r.refs">引用 {{ r.refs }}</template>
                  </span>
                </span>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="agents.length">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
            经手 AI
            <div slot="supporting-text" class="tab-block">
              <div class="agents-row">
                <span
                  v-for="a in agents"
                  :key="a.agent"
                  class="ag-chip"
                  :class="a.active ? 'active' : 'past'"
                >
                  <AgentLogo :agent="a.agent" :size="18" />
                  {{ agentName(a.agent) }}
                </span>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">checklist</span>
            任务
            <span v-if="tasks.length" slot="trailing" class="tiny">{{ tasks.length }}</span>
          </m3e-list-item>
          <TaskBatchItem v-if="selection && hub" :selection="selection" :hub="hub" />
          <m3e-list-action
            v-for="t in tasks"
            :key="t.id"
            class="sect-task-row"
            :class="{ 'is-selected': selection?.active && selection.isSelected(t.id) }"
            @click="onTaskClick(t, $event)"
            @contextmenu.prevent="onTaskContext(t, $event)"
            @keydown="onTaskKeydown(t, $event)"
          >
            <TaskSelectCheckbox v-if="selection?.active" slot="leading" :checked="selection.isSelected(t.id)" />
            <span class="sect-task-title">{{ taskTitle(t) }}</span>
            <span slot="supporting-text" class="sect-task-meta">
              <StatusChip plain>{{ statusLabel(t.status) }}</StatusChip>
              <span class="sect-task-agent" :title="agentName(t.agent)">{{ agentName(t.agent) }}</span>
            </span>
          </m3e-list-action>
          <m3e-list-item v-if="!tasks.length">
            <p class="quiet">暂无任务</p>
          </m3e-list-item>

          <m3e-list-item v-if="(sector.langs || []).length">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">pie_chart</span>
            构成
            <div slot="supporting-text" class="tab-block">
              <div class="langs">
                <span v-for="l in sector.langs" :key="l.name" class="lang">
                  <i :style="{ background: colorFor(l.name) }"></i>
                  {{ l.name }}
                  <span class="muted">{{ Math.round(l.share * 100) }}%</span>
                </span>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="(sector.dirty || []).length">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">edit_note</span>
            未提交
            <div slot="supporting-text" class="tab-block">
              <ul class="files">
                <li v-for="f in sector.dirty" :key="f" class="mono">
                  <span class="material-symbols-rounded wdot-ic" aria-hidden="true">warning</span>{{ f }}
                </li>
              </ul>
            </div>
          </m3e-list-item>

          <m3e-list-item v-if="(sector.tasks || []).length">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">call_split</span>
            任务分支
            <span slot="trailing" class="tiny">{{ sector.tasks.length }}</span>
          </m3e-list-item>
          <m3e-list-item v-for="t in sector.tasks" :key="t.branch">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">account_tree</span>
            <div class="task">
              <div class="row">
                <span class="mono branch">{{ t.branch }}</span>
                <StatusChip tone="accent">领先 {{ t.ahead }}</StatusChip>
              </div>
              <div class="task-sub" :title="fullTime(t.time)">{{ t.subject }} · {{ ago(t.time) }}</div>
              <div v-for="f in t.files" :key="f" class="task-file mono">{{ f }}</div>
            </div>
          </m3e-list-item>
        </m3e-list>

        <p
          v-if="!(sector.dirty || []).length && !(sector.tasks || []).length && !agents.length && !sector.desc"
          class="quiet"
        >
          无改动，无任务分支
        </p>
      </template>

      <!-- 职责卡 -->
      <template v-else-if="tab === 'charter'">
        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">assignment</span>
            职责卡
            <div slot="supporting-text" class="tab-block">
              <div class="charter-grid">
                <div class="field">
                  <label class="field-label" for="sector-charter-desc">职责（一句话）</label>
                  <textarea
                    id="sector-charter-desc"
                    class="form-ta"
                    aria-label="职责（一句话）"
                    rows="2"
                    autocomplete="off"
                    spellcheck="false"
                    :value="charter.desc"
                    @input="charter.desc = $event.target.value"
                  ></textarea>
                </div>
                <div class="field">
                  <label class="field-label" for="sector-charter-boundary">边界</label>
                  <textarea
                    id="sector-charter-boundary"
                    class="form-ta"
                    aria-label="边界"
                    rows="2"
                    autocomplete="off"
                    spellcheck="false"
                    :value="charter.boundary"
                    @input="charter.boundary = $event.target.value"
                  ></textarea>
                </div>
                <div class="field">
                  <label class="field-label" for="sector-charter-forbidden">禁区</label>
                  <textarea
                    id="sector-charter-forbidden"
                    class="form-ta"
                    aria-label="禁区"
                    rows="2"
                    autocomplete="off"
                    spellcheck="false"
                    :value="charter.forbidden"
                    @input="charter.forbidden = $event.target.value"
                  ></textarea>
                </div>
              </div>
              <div class="row">
                <m3e-button variant="tonal" size="small" @click="saveCharter">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">save</span>
                  保存职责
                </m3e-button>
              </div>
            </div>
          </m3e-list-item>

          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">library_books</span>
            约定 {{ knowledgeCount }} 条
            <span v-if="pendingReview" slot="trailing" class="review-note">{{ pendingReview }} 条待复核</span>
          </m3e-list-item>
          <m3e-list-item v-for="k in knowledge" :key="k.id" class="kb-item" :class="{ review: k.needs_review }">
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">menu_book</span>
            <div class="tab-block">
              <span class="kchips">
                <span class="kchip" :class="k.kind === 'consensus' ? 'consensus' : 'norm'">
                  {{ k.kind === "consensus" ? "共识" : "规范" }}
                </span>
                <span v-if="k.needs_review" class="kchip warn">待复核</span>
              </span>
              <MarkdownView class="ktxt" :source="k.text" />
              <MarkdownView v-if="k.needs_review && k.review_note" class="ktiny" :source="k.review_note" inline />
            </div>
          </m3e-list-item>
          <m3e-list-item v-if="!knowledgeCount">
            <p class="quiet">暂无专属约定</p>
          </m3e-list-item>
          <m3e-list-item>
            <m3e-button variant="text" size="small" @click="$emit('open-knowledge')">
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">library_books</span>
              管理知识库
            </m3e-button>
          </m3e-list-item>
        </m3e-list>

        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">tune</span>
            自定义板块
            <div slot="supporting-text" class="tab-block">
              <div class="meta-grid">
                <m3e-text-field
                  class="field"
                  label="名称"
                  variant="outlined"
                  :value="meta.name"
                  @input="meta.name = $event.target.value"
                ></m3e-text-field>
                <m3e-text-field
                  class="field short"
                  label="图标"
                  variant="outlined"
                  placeholder="widgets"
                  :value="meta.icon"
                  @input="meta.icon = $event.target.value"
                ></m3e-text-field>
              </div>
              <div class="row">
                <label class="pin-check">
                  <m3e-checkbox
                    :checked="meta.pinned"
                    @change="meta.pinned = $event.target.checked"
                  ></m3e-checkbox>
                  置顶
                </label>
                <m3e-button variant="tonal" size="small" @click="saveMeta">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">tune</span>
                  保存外观
                </m3e-button>
                <m3e-button v-if="sector.inferred" variant="text" size="small" @click="$emit('ignore')">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">visibility_off</span>
                  忽略板块
                </m3e-button>
                <m3e-button v-else variant="text" size="small" @click="$emit('restore')">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                  恢复默认
                </m3e-button>
              </div>
              <p class="tiny">
                跨目录板块在 <code>.project-os/sectors.json</code> 的 <code>custom</code> 中配置。
              </p>
            </div>
          </m3e-list-item>
        </m3e-list>
      </template>

      <!-- 历史 -->
      <template v-else>
        <m3e-list variant="segmented">
          <m3e-list-item>
            <span slot="leading" class="material-symbols-rounded" aria-hidden="true">history</span>
            历史
            <span v-if="timeline.length" slot="trailing" class="tiny">{{ timeline.length }}</span>
          </m3e-list-item>
          <m3e-list-item v-if="!timeline.length">
            <p class="quiet">暂无历史记录</p>
          </m3e-list-item>
          <m3e-list-item
            v-for="(it, i) in timeline"
            :key="i"
            class="tl-item"
            :class="it.kind"
            @contextmenu.prevent="it.kind === 'task' ? onHistoryContext(it.task, $event) : null"
            @keydown="it.kind === 'task' ? onHistoryKeydown(it.task, $event) : null"
          >
            <span slot="leading" class="tl-dot material-symbols-rounded" aria-hidden="true">
              {{ it.kind === "task" ? "checklist" : it.kind === "commit" ? "commit" : "menu_book" }}
            </span>
            <div class="tl-main">
              <template v-if="it.kind === 'task'">
                <m3e-button variant="text" size="extra-small" class="tl-link" @click="$emit('open-task', it.task.id)">
                  {{ taskTitle(it.task) }}
                </m3e-button>
                <span class="tl-sub">
                  {{ it.task.agent || "—" }} · {{ statusLabel(it.task.status) }}
                  <template v-if="(it.task.changed_files || []).length"> · 改 {{ it.task.changed_files.length }} 文件</template>
                </span>
              </template>
              <template v-else-if="it.kind === 'commit'">
                <span class="tl-title">{{ it.commit.subject || "无提交说明" }}</span>
                <span class="tl-sub">
                  <span class="mono">{{ it.commit.hash }}</span> · {{ it.commit.author }}
                  <template v-if="(it.commit.files || []).length"> · {{ it.commit.files.length }} 文件</template>
                </span>
                <span v-for="f in (it.commit.files || []).slice(0, 3)" :key="f" class="mono tl-file">{{ f }}</span>
              </template>
              <template v-else>
                <MarkdownView class="tl-title" :source="it.item.text" inline />
                <span class="tl-sub">
                  {{ it.item.kind === "consensus" ? "共识" : "规范" }}
                  <template v-if="it.item.needs_review"> · 待复核</template>
                </span>
              </template>
              <span class="tl-time" :title="fullTime(it.ts)">{{ ago(it.ts) }}</span>
            </div>
          </m3e-list-item>
        </m3e-list>
      </template>
    </div>

    <template #actions>
      <m3e-button v-if="sector" variant="text" size="small" @click="$emit('open-activity')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">timeline</span>
        板块活动
      </m3e-button>
      <m3e-button v-if="sector && sector.dir !== '.'" variant="text" size="small" @click="$emit('open-tasks')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">filter_list</span>
        板块任务
      </m3e-button>
      <m3e-button variant="tonal" @click="$emit('new-task')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add_task</span>
        新建任务
      </m3e-button>
      <m3e-button variant="filled" @click="$emit('close')">关闭</m3e-button>
    </template>
  </AppDialog>
</template>

<style scoped src="./SectorDetailDialog.css"></style>
