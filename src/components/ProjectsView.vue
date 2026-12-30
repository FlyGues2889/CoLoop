<script setup>
import PageHeader from "./PageHeader.vue";
import SectionLabel from "./SectionLabel.vue";
import EmptyState from "./EmptyState.vue";
import StatusChip from "./StatusChip.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import SectorCard from "./SectorCard.vue";
import SectorDetailDialog from "./SectorDetailDialog.vue";
import MapSnapshotDialog from "./MapSnapshotDialog.vue";
import TaskDispatchDialog from "./TaskDispatchDialog.vue";
import TaskMergeDialogs from "./TaskMergeDialogs.vue";
import BatchConfirmDialog from "./BatchConfirmDialog.vue";
import { useProjectsView } from "../composables/useProjectsView.js";

const {
  proj,
  go,
  FOCUS_FILTERS,
  liveFirst,
  taskTitle,
  openLive,
  onLiveContext,
  onLiveKeydown,
  fmtElapsed,
  nowMs,
  liveStartedAt,
  liveRest,
  refreshing,
  scan,
  adding,
  addFirst,
  info,
  focusCounts,
  focusSel,
  onFocusChange,
  staleHint,
  onLayerChange,
  showCoupling,
  showHeat,
  snapOpen,
  snapshots,
  runningTasks,
  wholeProjectWritable,
  writableIds,
  sectorLabel,
  sectors,
  atlasRef,
  view,
  zoom,
  heatColor,
  crumbTo,
  mainSectors,
  lineData,
  tintOf,
  zoomInto,
  sectorState,
  sectorAgents,
  cardWidthOf,
  isDimmed,
  liveOf,
  badgesOf,
  flagsBySector,
  cardHeat,
  relatedCount,
  isHighlight,
  langRank,
  pickSector,
  onHover,
  onLeave,
  pickDirCard,
  size,
  rootSector,
  detail,
  detailId,
  detailLabel,
  sectorTasks,
  knowledgeBySector,
  statusLabel,
  detailRelated,
  selection,
  hub,
  openNewTaskIn,
  openTaskFrom,
  openTasksOfDetail,
  openActivityOfDetail,
  openKnowledgeFromDetail,
  saveCharter,
  saveMeta,
  ignoreSector,
  restoreSector,
  dispatchTask,
  workAgents,
  workContracts,
  workUnattendedIds,
  actions,
  confirmDispatchFromDialog,
  reproposeFromDialog,
  mfGateWarn,
  mfGateWarnTitle,
  mfMergeDlg,
  mergeFlow,
  loadError,
  exportMap,
  ago,
  fullTime,
  setFocusSel,
  setSnapOpen,
  setDetailId,
  setDispatchTask,
} = useProjectsView();
</script>

<template>
  <m3e-content-pane class="page map-page">
    <PageHeader title="地图">
      <template #actions>
        <div v-if="liveFirst" class="live-head">
          <m3e-button
            variant="filled"
            size="small"
            class="live-head-btn"
            :title="`查看 ${taskTitle(liveFirst)} 的实时事件`"
            @click="openLive(liveFirst)"
            @contextmenu.prevent="onLiveContext(liveFirst, $event)"
            @keydown="onLiveKeydown(liveFirst, $event)"
          >
            <span class="material-symbols-rounded spin" slot="icon" aria-hidden="true">progress_activity</span>
            <span class="lj-title">{{ taskTitle(liveFirst) }}</span>
            <span class="lj-time">{{ fmtElapsed(nowMs - liveStartedAt(liveFirst)) }}</span>
          </m3e-button>
          <template v-if="liveRest.length">
            <m3e-button
              variant="tonal"
              size="small"
              class="live-more-btn"
              :aria-label="`还有 ${liveRest.length} 个执行中任务`"
              :title="`还有 ${liveRest.length} 个执行中任务`"
            >
              <m3e-menu-trigger for="live-more-menu">+{{ liveRest.length }}</m3e-menu-trigger>
            </m3e-button>
            <m3e-menu id="live-more-menu" class="live-more-menu" position-x="before" position-y="below">
              <m3e-menu-item
                v-for="t in liveRest"
                :key="t.id"
                @click="openLive(t)"
                @contextmenu.prevent="onLiveContext(t, $event)"
                @keydown="onLiveKeydown(t, $event)"
              >
                <span slot="icon" class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
                <span class="live-more-item">{{ taskTitle(t) }}</span>
                <span class="live-more-time">{{ fmtElapsed(nowMs - liveStartedAt(t)) }}</span>
              </m3e-menu-item>
            </m3e-menu>
          </template>
        </div>
      </template>
    </PageHeader>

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
    <EmptyState v-if="!proj.root" icon="folder_open" title="添加项目" brand fill>
      <m3e-button variant="filled" :disabled="adding" @click="addFirst">
        {{ adding ? "正在打开…" : "选择本机文件夹" }}
      </m3e-button>
    </EmptyState>

    <template v-else-if="info">
      <p v-if="info.note" class="note">{{ info.note }}</p>

      <SectionLabel title="板块" />

      <!-- 顶部筛选 / 图层工具条 -->
      <div class="map-bar" role="toolbar" aria-label="地图筛选与图层">
        <div class="focus-row">
          <m3e-button-group
            class="focus-group"
            variant="connected"
            size="extra-small"
            multi
            aria-label="按板块状态筛选"
            @change="onFocusChange"
          >
            <m3e-button
              v-for="f in FOCUS_FILTERS"
              :key="f.id"
              class="focus-btn"
              :class="{ none: !focusCounts[f.id] && !focusSel.includes(f.id) }"
              :variant="focusSel.includes(f.id) ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              :data-focus="f.id"
              :selected="focusSel.includes(f.id)"
              :title="f.id === 'stale' ? staleHint() : `只看${f.label}板块`"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{ f.icon }}</span>
              {{ f.label }}
              <span class="fcnt">{{ focusCounts[f.id] }}</span>
            </m3e-button>
          </m3e-button-group>
          <m3e-button v-if="focusSel.length" variant="text" size="extra-small" @click="setFocusSel([])">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">close</span>清除
          </m3e-button>
        </div>
        <div class="layer-row">
          <m3e-button-group
            class="layer-group"
            variant="connected"
            size="extra-small"
            multi
            aria-label="地图图层"
            @change="onLayerChange"
          >
            <m3e-button
              :variant="showCoupling ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              data-layer="coupling"
              :selected="showCoupling"
              title="高亮常一起改动的板块并连线（Git 共变提交 + 任务引用）"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">hub</span>
              关联
            </m3e-button>
            <m3e-button
              :variant="showHeat ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              data-layer="heat"
              :selected="showHeat"
              title="按近 7 / 30 天提交标记活跃度"
            >
              <span class="material-symbols-rounded" slot="icon" aria-hidden="true">local_fire_department</span>
              活跃度
            </m3e-button>
          </m3e-button-group>
          <span class="grow"></span>
          <m3e-button
            variant="tonal"
            size="extra-small"
            title="地图快照对比与导出"
            @click="setSnapOpen(true)"
          >
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">compare</span>
            快照
            <span v-if="snapshots.length" class="fcnt">{{ snapshots.length }}</span>
          </m3e-button>
        </div>
      </div>

      <!-- 实时施工：Agent 可写范围 -->
      <div
        v-if="runningTasks.length"
        class="writable-bar"
        @contextmenu.prevent="liveFirst ? onLiveContext(liveFirst, $event) : null"
        @keydown="liveFirst ? onLiveKeydown(liveFirst, $event) : null"
      >
        <span class="material-symbols-rounded" aria-hidden="true">shield</span>
        <b>Agent 可写范围</b>
        <template v-if="wholeProjectWritable">
          <span class="wb-tag">整个项目</span>
        </template>
        <template v-else>
          <span v-for="sid in [...writableIds]" :key="sid" class="wb-tag">
            {{ sectorLabel(sectors.find((s) => s.id === sid), sectors) || sid }}
          </span>
        </template>
        <span class="wb-note">其余板块已置灰</span>
      </div>

      <!-- 嵌套圆角矩形项目地图 -->
      <section
        ref="atlasRef"
        class="atlas"
        :aria-label="`${info.name} 项目地图`"
      >
        <div class="atlas-head">
          <nav v-if="view.crumbs.length > 1" class="crumbs" aria-label="当前位置">
            <template v-for="(c, i) in view.crumbs" :key="i">
              <span v-if="i" class="crumb-sep material-symbols-rounded" aria-hidden="true">chevron_right</span>
              <m3e-button
                v-if="i < view.crumbs.length - 1"
                variant="text"
                size="extra-small"
                class="crumb"
                @click="crumbTo(c.parts)"
              >{{ c.label }}</m3e-button>
              <span v-else class="crumb cur" aria-current="page">{{ c.label }}</span>
            </template>
          </nav>
          <div v-else class="atlas-title">
            <b>{{ info.name }}</b>
            <span class="tiny">{{ mainSectors.length }} 板块</span>
          </div>
          <span v-if="view.crumbs.length > 1" class="grow"></span>
          <span v-if="view.crumbs.length > 1" class="tiny atlas-count">{{ view.totalCards }} 板块</span>
        </div>

        <!-- 关联层连线 -->
        <svg v-if="showCoupling && lineData.length" class="edges" aria-hidden="true">
          <line
            v-for="ln in lineData"
            :key="ln.to"
            :x1="ln.x1"
            :y1="ln.y1"
            :x2="ln.x2"
            :y2="ln.y2"
            :stroke-width="ln.w"
            class="edge"
          />
        </svg>

        <div class="atlas-blocks">
          <template v-for="(blk, bi) in view.blocks" :key="blk.key">
            <div
              v-if="blk.type === 'group'"
              class="grp"
              :style="{ '--grp': tintOf(bi) }"
            >
              <button type="button" class="grp-head nav-item" :title="`放大进入 ${blk.path}`" @click="zoomInto(blk.path)">
                <span class="grp-name">{{ blk.name }}</span>
                <span class="tiny">{{ blk.items.length }}</span>
              </button>
              <div class="grp-kids">
                <SectorCard
                  v-for="k in blk.items"
                  :key="k.s.id"
                  :sector="k.s"
                  :label="k.label"
                  :state="sectorState(k.s)"
                  :agents="sectorAgents[k.s.id] || []"
                  :width="cardWidthOf(k.s)"
                  :dimmed="isDimmed(k.s)"
                  :locked="runningTasks.length > 0 && !wholeProjectWritable && !writableIds.has(k.s.id)"
                  :writable="runningTasks.length > 0 && (wholeProjectWritable || writableIds.has(k.s.id))"
                  :live="liveOf(k.s)"
                  :badges="badgesOf(k.s, flagsBySector[k.s.id])"
                  :heat="cardHeat(k.s)"
                  :related="relatedCount(k.s.id)"
                  :highlight="isHighlight(k.s)"
                  :lang-rank="langRank"
                  @pick="pickSector"
                  @hover="onHover"
                  @leave="onLeave"
                />
              </div>
            </div>
            <div v-else class="solo-row">
              <SectorCard
                v-for="k in blk.items"
                :key="k.s.id"
                :sector="k.s"
                :label="k.label"
                :state="sectorState(k.s)"
                :agents="sectorAgents[k.s.id] || []"
                :width="cardWidthOf(k.s)"
                :dimmed="isDimmed(k.s)"
                :locked="runningTasks.length > 0 && !wholeProjectWritable && !writableIds.has(k.s.id)"
                :writable="runningTasks.length > 0 && (wholeProjectWritable || writableIds.has(k.s.id))"
                :live="liveOf(k.s)"
                :badges="badgesOf(k.s, flagsBySector[k.s.id])"
                :heat="cardHeat(k.s)"
                :related="relatedCount(k.s.id)"
                :highlight="isHighlight(k.s)"
                :lang-rank="langRank"
                @pick="pickSector"
                @hover="onHover"
                @leave="onLeave"
              />
            </div>
          </template>

          <!-- 子目录卡片（只读目录信息，可继续下钻） -->
          <div v-if="view.dirCards.length" class="dir-grid">
            <button
              v-for="c in view.dirCards"
              :key="c.path"
              type="button"
              class="dir-card nav-item"
              :class="{ leaf: !(c.children || []).length }"
              :title="(c.children || []).length ? `放大进入 ${c.path}` : `${c.path} 没有子目录`"
              @click="pickDirCard(c)"
            >
              <span class="material-symbols-rounded dir-icon" aria-hidden="true">
                {{ (c.children || []).length ? "folder" : "folder_open" }}
              </span>
              <span class="dir-main">
                <span class="dir-name">{{ c.name }}</span>
                <span class="dir-meta">{{ c.files }} 文件 · {{ size(c.bytes) }}</span>
              </span>
              <span v-if="(c.children || []).length" class="dir-sub">{{ c.children.length }} 项</span>
            </button>
          </div>

          <p v-if="!view.blocks.length && !view.dirCards.length" class="quiet atlas-empty">
            此目录没有板块
          </p>

          <div v-if="!zoom.length && langRank.length" class="legend-row">
            <span class="legend-items">
              <span v-for="ln in langRank" :key="ln" class="lg">
                <i :style="{ background: `var(--lang-${Math.min(langRank.indexOf(ln), 5) + 1})` }"></i>{{ ln }}
              </span>
            </span>
          </div>
          <div v-if="showHeat" class="legend-row">
            <span class="legend-items heat-legend">
              <span class="lg"><i class="heat-dot" :style="{ background: heatColor(0) }"></i>冷（14 天无提交）</span>
              <span class="lg"><i class="heat-dot" :style="{ background: heatColor(0.5) }"></i>温（近 30 天有提交）</span>
              <span class="lg"><i class="heat-dot" :style="{ background: heatColor(1) }"></i>热（近 7 天活跃）</span>
            </span>
          </div>
          <div v-if="showCoupling" class="legend-row">
            <span class="legend-items">
              <span class="lg"><span class="line-legend"></span>线越粗，两个板块越常一起改动</span>
            </span>
          </div>
        </div>

        <!-- 根目录直属文件入口 -->
        <div v-if="!zoom.length && rootSector" class="root-entry">
          <button type="button" class="root-btn nav-item" title="根目录直属文件" @click="setDetailId(rootSector.id)">
            <span class="material-symbols-rounded" aria-hidden="true">folder_open</span>
            <span>直属文件</span>
            <span class="tiny">{{ rootSector.files }} 文件 · {{ size(rootSector.bytes) }}</span>
            <span v-if="(rootSector.dirty || []).length" class="root-dirty">{{ rootSector.dirty.length }} 处未提交</span>
          </button>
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
          <m3e-action-list variant="segmented" class="branches" aria-label="项目分支">
            <m3e-list-action v-for="b in info.branches" :key="b.name" class="brow nav-item" @click="go('branches')">
              <StatusChip
                slot="leading"
                class="brow-state"
                :tone="b.name === info.branch ? 'accent' : b.name.startsWith('task/') ? 'ok' : 'neutral'"
              >
                {{ b.name === info.branch ? "当前" : b.name.startsWith("task/") ? "任务" : "分支" }}
              </StatusChip>
              <span class="mono bname" :title="b.name">{{ b.name }}</span>
              <span slot="supporting-text" class="bsub">{{ b.subject || "无提交" }}</span>
              <span slot="trailing" class="brow-trail">
                <span class="brow-stats">
                  <span v-if="b.ahead" class="tiny">领先 {{ b.ahead }}</span>
                  <span v-if="b.changed" class="tiny">改 {{ b.changed }} 文件</span>
                  <span class="tiny" :title="fullTime(b.time)">{{ ago(b.time) }}</span>
                </span>
              </span>
            </m3e-list-action>
          </m3e-action-list>
        </m3e-card>
      </template>
    </template>

    <EmptyState v-else-if="loadError" icon="error" :title="loadError" fill />
    <PageSkeleton v-else variant="map" />

    <!-- 板块详情弹窗 -->
    <SectorDetailDialog
      :open="!!detail"
      :sector="detail"
      :label="detailLabel"
      :agents="detail ? sectorAgents[detail.id] || [] : []"
      :tasks="detail ? sectorTasks[detail.id] || [] : []"
      :knowledge="detail ? knowledgeBySector[detail.id] || [] : []"
      :lang-rank="langRank"
      :status-label="statusLabel"
      :related="detailRelated"
      :selection="selection"
      :hub="hub"
      @close="setDetailId(null)"
      @new-task="openNewTaskIn(detail ? detail.id : '')"
      @open-task="openTaskFrom"
      @open-tasks="openTasksOfDetail"
      @open-activity="openActivityOfDetail"
      @open-knowledge="openKnowledgeFromDetail"
      @save-charter="saveCharter"
      @save-meta="saveMeta"
      @ignore="ignoreSector"
      @restore="restoreSector"
    />

    <!-- 派发确认弹窗（共享组件） -->
    <TaskDispatchDialog
      :task="dispatchTask"
      :title="dispatchTask ? taskTitle(dispatchTask) : ''"
      :agents="workAgents"
      :info="info"
      :contracts="workContracts"
      :unattended-ids="workUnattendedIds"
      :busy="dispatchTask ? actions.taskBusy(dispatchTask.id) : false"
      @close="setDispatchTask(null)"
      @confirm="confirmDispatchFromDialog"
      @repropose="reproposeFromDialog"
    />

    <!-- 合并门禁 / 脏改动重叠确认弹窗 -->
    <TaskMergeDialogs
      :gate-warn="mfGateWarn"
      :gate-title="mfGateWarnTitle"
      :merge-dlg="mfMergeDlg"
      @cancel-gate="mergeFlow.cancelGateWarn()"
      @confirm-gate="mergeFlow.confirmGateWarn()"
      @cancel-dirty="mergeFlow.cancelMergeDirty()"
      @confirm-dirty="mergeFlow.confirmMergeDirty($event)"
    />

    <!-- 批量操作确认弹窗 -->
    <BatchConfirmDialog
      :open="!!hub.runner.confirm"
      :plan="hub.runner.confirm"
      @confirm="hub.runner.confirmRun()"
      @cancel="hub.runner.cancelAsk()"
    />

    <!-- 快照对比弹窗 -->
    <MapSnapshotDialog
      :open="snapOpen"
      :snapshots="snapshots"
      @close="setSnapOpen(false)"
      @export="exportMap"
    />
  </m3e-content-pane>
</template>

<style scoped src="./ProjectsView.css"></style>
