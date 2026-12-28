<script setup>
import PageHeader from "./PageHeader.vue";
import EmptyState from "./EmptyState.vue";
import PageSkeleton from "./PageSkeleton.vue";
import PageFab from "./PageFab.vue";
import AppDialog from "./AppDialog.vue";
import AgentLogo from "./AgentLogo.vue";
import MarkdownView from "./MarkdownView.vue";
import DetailNotice from "./DetailNotice.vue";
import { useKnowledgeView } from "../composables/useKnowledgeView.js";

const {
  proj,
  go,
  sectors,
  sectorName,
  KINDS,
  FILTERS,
  SORTS,
  items,
  search,
  filter,
  sortBy,
  selectedId,
  loading,
  refreshing,
  saving,
  detail,
  editor,
  confirmDel,
  KB_PAGES,
  kbPage,
  sharedData,
  availablePlatforms,
  sharedMcps,
  sharedSkills,
  sharedWarnings,
  sharedLoading,
  sharedError,
  sharedScannedAt,
  integrationsState,
  refreshShared,
  refreshAll,
  setMenu,
  normKind,
  when,
  sourceLabel,
  counts,
  shown,
  emptyState,
  markdownToPlain,
  pickItem,
  closeDetail,
  openAdd,
  openEdit,
  editFromDetail,
  saveEditor,
  toggleKind,
  markReviewed,
  duplicate,
  askRemove,
  doRemove,
} = useKnowledgeView();
</script>

<template>
  <m3e-content-pane class="page kb-page" :class="{ 'fixed-layout': !!proj.root }">
    <div class="kb-body">
    <PageHeader title="知识库" />

    <!-- 右下角 FAB：主动作（添加条目，仅「规范与共识」页）在上，辅助动作（刷新）其次 -->
    <PageFab v-if="proj.root">
      <m3e-fab
        v-if="kbPage === 'knowledge' && items.length"
        variant="primary"
        :disabled="loading"
        aria-label="添加知识条目"
        title="添加知识条目"
        @click="openAdd"
      >
        <span class="material-symbols-rounded" aria-hidden="true">add</span>
      </m3e-fab>
      <m3e-fab
        variant="secondary-container"
        size="small"
        :disabled="refreshing"
        :aria-label="refreshing ? '刷新中' : '刷新知识库'"
        :title="refreshing ? '刷新中' : '刷新知识库'"
        @click="refreshAll"
      >
        <span
          class="material-symbols-rounded"
          :class="{ spin: refreshing }"
          aria-hidden="true"
        >{{ refreshing ? "progress_activity" : "refresh" }}</span>
      </m3e-fab>
    </PageFab>

    <EmptyState
      v-if="!proj.root"
      icon="folder_open"
      title="暂无项目"
      brand
      fill
    >
      <m3e-button variant="filled" @click="go('map')">
        打开地图
      </m3e-button>
    </EmptyState>

    <PageSkeleton v-else-if="loading" variant="knowledge" />

    <template v-else>
      <div class="split kb-split">
        <!-- 三类展示：左导航沿用设置页的 segmented list 样式 -->
        <div class="list kb-nav">
          <m3e-selection-list
            variant="segmented"
            hide-selection-indicator
            class="kb-nav-list"
            aria-label="知识库分类"
            @change="kbPage = $event.target.value || kbPage"
          >
            <m3e-list-option
              v-for="p in KB_PAGES"
              :key="p.id"
              :value="p.id"
              :selected="kbPage === p.id"
              class="nav-item"
            >
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{ p.icon }}</span>
              {{ p.label }}
            </m3e-list-option>
          </m3e-selection-list>
        </div>

        <div class="detail-col">
          <m3e-card class="detail kb-detail">
            <div v-if="kbPage === 'knowledge'" class="detail-fixed">
              <!-- 规范与共识：搜索 / 筛选 / 排序，与任务页一致 -->
              <div class="kb-tools">
        <div class="list-tools">
          <m3e-search-bar
            class="kb-search"
            clearable
            clear-label="清空搜索"
            @input="search = $event.target.value"
            @clear="search = ''"
          >
            <span slot="leading" class="material-symbols-rounded kb-search-ic" aria-hidden="true">search</span>
            <input
              slot="input"
              aria-label="搜索知识库"
              placeholder="搜索知识库"
              autocomplete="off"
              autocorrect="off"
              autocapitalize="off"
              spellcheck="false"
              :value="search"
              @input="search = $event.target.value"
            />
          </m3e-search-bar>
        </div>

        <div class="filter-row" role="toolbar" aria-label="知识库筛选与排序">
          <m3e-button-group
            class="filter-group"
            variant="connected"
            size="extra-small"
            aria-label="按类型筛选知识库"
            @change="filter = $event.target.dataset.filter || filter"
          >
            <m3e-button
              v-for="f in FILTERS"
              :key="f.id"
              :variant="filter === f.id ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              :data-filter="f.id"
              :selected="filter === f.id"
              :aria-label="`${f.label} · ${counts[f.id]}`"
              :title="`${f.label} · ${counts[f.id]}`"
            >
              {{ f.label }}
              <span class="fcnt">{{ counts[f.id] }}</span>
            </m3e-button>
          </m3e-button-group>
          <span class="grow"></span>
          <m3e-button-group
            class="sort-group"
            variant="connected"
            size="extra-small"
            aria-label="知识库排序"
            @change="sortBy = $event.target.dataset.sort || sortBy"
          >
            <m3e-button
              v-for="o in SORTS"
              :key="o.id"
              :variant="sortBy === o.id ? 'tonal' : 'text'"
              size="extra-small"
              toggle
              :data-sort="o.id"
              :selected="sortBy === o.id"
              :aria-label="o.label"
              :title="o.label"
            >
              {{ o.label }}
            </m3e-button>
          </m3e-button-group>
        </div>
              </div>
            </div>

            <div class="detail-panel kb-panel">
              <!-- 页一：规范与共识条目。正文最多 3 行，点击打开详情弹窗，右侧「更多」提供操作菜单 -->
              <template v-if="kbPage === 'knowledge'">
              <div class="kb-list-wrap">
        <EmptyState
          v-if="!shown.length"
          :icon="emptyState.icon"
          :title="emptyState.title"
          :sub="!items.length ? '记录项目里的规范和共识，方便后续查阅。' : ''"
        >
          <m3e-button v-if="!items.length" variant="filled" @click="openAdd">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
            新建条目
          </m3e-button>
        </EmptyState>
        <m3e-selection-list
          v-else
          variant="segmented"
          hide-selection-indicator
          class="kb-list"
          aria-label="知识库条目"
          @change="pickItem($event.target.value)"
        >
          <m3e-list-option
            v-for="it in shown"
            :key="it.id"
            :value="it.id"
            :selected="selectedId === it.id"
            class="kb-item nav-item"
          >
            <span class="kb-item-top">
              <span
                class="kb-kind"
                :class="{ consensus: normKind(it.kind) === 'consensus' }"
                aria-hidden="true"
              >
                <span class="material-symbols-rounded" aria-hidden="true">{{ KINDS[normKind(it.kind)].icon }}</span>
              </span>
              <span class="kb-text">{{ markdownToPlain(it.text) }}</span>
              <span class="kb-more">
                <m3e-icon-button
                  variant="standard"
                  size="small"
                  aria-label="更多操作"
                  title="更多操作"
                  @click.stop
                  @keydown.stop
                >
                  <m3e-menu-trigger :for="`kb-menu-${it.id}`">
                    <span class="material-symbols-rounded" aria-hidden="true">more_vert</span>
                  </m3e-menu-trigger>
                </m3e-icon-button>
              </span>
            </span>
            <span slot="supporting-text" class="kb-meta">
              <span>{{ KINDS[normKind(it.kind)].label }}</span>
              <span v-if="it.sector_id" class="kb-meta-sector">· 板块：{{ sectorName(it.sector_id) }}</span>
              <span v-else>· 全项目通用</span>
              <span v-if="it.needs_review" class="kb-review-badge">待复核</span>
              <span>· {{ sourceLabel(it) }}</span>
              <span v-if="it.updated_at || it.created_at">· {{ when(it.updated_at || it.created_at) }}</span>
            </span>
          </m3e-list-option>
        </m3e-selection-list>
              </div>
              </template>

              <!-- 页二 / 页三：共享 MCP、共享 Skill（数据来自本机所有 Agent 平台的探测结果） -->
              <template v-else>
                <div class="kb-shared-bar">
                  <div class="kb-shared-platforms" aria-label="已探测的 Agent 平台">
                    <template v-if="availablePlatforms.length">
                      <span
                        v-for="p in availablePlatforms"
                        :key="p.id"
                        class="kb-platform"
                        :title="p.paths && p.paths.length ? p.paths.join('\n') : p.name"
                      >
                        <AgentLogo :agent="p.id" :size="14" />
                        <span class="kb-platform-name">{{ p.name }}</span>
                        <span class="kb-platform-count">{{ p.mcp_count }} MCP · {{ p.skill_count }} Skill</span>
                      </span>
                    </template>
                    <span v-else-if="sharedLoading" class="kb-shared-hint">正在探测本机 Agent 平台…</span>
                    <span v-else class="kb-shared-hint">未探测到可用的 Agent 平台</span>
                  </div>
                  <span v-if="sharedScannedAt" class="kb-shared-sub">探测于 {{ sharedScannedAt }}</span>
                  <m3e-button
                    variant="tonal"
                    size="extra-small"
                    :disabled="sharedLoading"
                    aria-label="重新探测本机 Agent 平台"
                    title="重新探测本机 Agent 平台"
                    @click="refreshShared"
                  >
                    <span
                      class="material-symbols-rounded"
                      slot="icon"
                      :class="{ spin: integrationsState.refreshing }"
                      aria-hidden="true"
                    >{{ integrationsState.refreshing ? "progress_activity" : "refresh" }}</span>
                    {{ integrationsState.refreshing ? "探测中" : "重新探测" }}
                  </m3e-button>
                </div>

          <DetailNotice
            v-if="sharedError"
            tone="bad"
            icon="error"
            title="探测本机 Agent 平台失败"
            :detail="sharedError"
          >
            <template #action>
              <m3e-button
                variant="tonal"
                size="extra-small"
                :disabled="sharedLoading"
                @click="refreshShared"
              >重试</m3e-button>
            </template>
          </DetailNotice>
          <DetailNotice
            v-if="sharedWarnings.length"
            tone="warn"
            icon="warning"
            title="部分配置读取失败（其余平台不受影响）"
            :detail="sharedWarnings.join('\n')"
          />

          <template v-if="kbPage === 'mcp'">
                  <p v-if="sharedLoading && !sharedData" class="kb-shared-empty">正在探测本机 MCP 配置…</p>
                  <EmptyState
                    v-else-if="!sharedMcps.length"
                    icon="extension"
                    title="本机尚未发现可共享的 MCP"
                  />
                  <m3e-list v-else variant="segmented" class="kb-res-list" aria-label="共享 MCP 列表">
                    <m3e-list-item v-for="m in sharedMcps" :key="m.name" class="kb-res-item">
                      <span slot="leading" class="material-symbols-rounded kb-res-ic" aria-hidden="true">extension</span>
                      <span class="kb-res-name mono">{{ m.name }}</span>
                      <span slot="trailing" class="kb-res-tag">{{ m.transport || "stdio" }}</span>
                      <span slot="supporting-text" class="kb-res-sources">
                        <span class="kb-res-label">来源</span>
                        <span
                          v-for="(s, i) in m.sources"
                          :key="`${s.platform_id}-${i}`"
                          class="kb-source"
                          :title="`${s.platform_name}：${s.path}`"
                          :aria-label="`来源平台：${s.platform_name}，路径：${s.path}`"
                        >
                          <AgentLogo :agent="s.platform_id" :size="13" />
                          <span>{{ s.platform_name }}</span>
                        </span>
                      </span>
                    </m3e-list-item>
                  </m3e-list>
                </template>

            <template v-else>
                  <p v-if="sharedLoading && !sharedData" class="kb-shared-empty">正在探测本机 Skill 配置…</p>
                  <EmptyState
                    v-else-if="!sharedSkills.length"
                    icon="auto_awesome"
                    title="本机尚未发现可共享的 Skill"
                  />
                  <m3e-list v-else variant="segmented" class="kb-res-list" aria-label="共享 Skill 列表">
                    <m3e-list-item v-for="s in sharedSkills" :key="s.name" class="kb-res-item">
                      <span slot="leading" class="material-symbols-rounded kb-res-ic" aria-hidden="true">auto_awesome</span>
                      <span class="kb-res-name">{{ s.name }}</span>
                      <span slot="supporting-text" class="kb-res-sources">
                        <span class="kb-res-label">来源</span>
                        <span
                          v-for="(src, i) in s.sources"
                          :key="`${src.platform_id}-${i}`"
                          class="kb-source"
                          :title="`${src.platform_name}：${src.path}`"
                          :aria-label="`来源平台：${src.platform_name}，路径：${src.path}`"
                        >
                          <AgentLogo :agent="src.platform_id" :size="13" />
                          <span>{{ src.platform_name }}</span>
                        </span>
                      </span>
                    </m3e-list-item>
                  </m3e-list>
                </template>
              </template>
            </div>
          </m3e-card>
        </div>
      </div>

      <!-- 条目操作菜单：查看详情 / 编辑 / 转换分类 / 复制为新条目 / 删除 -->
      <m3e-menu
        v-for="it in items"
        :id="`kb-menu-${it.id}`"
        :key="`kb-menu-${it.id}`"
        :ref="(el) => setMenu(it.id, el)"
        position-x="before"
        position-y="below"
      >
        <m3e-menu-item @click="pickItem(it.id)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">visibility</span>
          查看详情
        </m3e-menu-item>
        <m3e-menu-item @click="openEdit(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">edit</span>
          编辑
        </m3e-menu-item>
        <m3e-menu-item @click="toggleKind(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">swap_horiz</span>
          {{ normKind(it.kind) === "norm" ? "转为共识" : "转为规范" }}
        </m3e-menu-item>
        <m3e-menu-item v-if="it.needs_review" @click="markReviewed(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">task_alt</span>
          标为已复核
        </m3e-menu-item>
        <m3e-menu-item @click="duplicate(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">content_copy</span>
          复制为新条目
        </m3e-menu-item>
        <m3e-menu-gap></m3e-menu-gap>
        <m3e-menu-item @click="askRemove(it)">
          <span slot="icon" class="material-symbols-rounded" aria-hidden="true">delete</span>
          删除
        </m3e-menu-item>
      </m3e-menu>
    </template>

    <!-- 详情弹窗：完整内容 -->
    <AppDialog :open="!!detail" dismissible min-width="480px" max-width="560px" @close="closeDetail">
      <template #header>
        <div class="dlg-title">{{ detail ? KINDS[normKind(detail.kind)].label : "知识条目" }}</div>
        <div v-if="detail" class="dlg-sub">
          {{ sourceLabel(detail) }}<template v-if="detail.updated_at || detail.created_at"> · {{ when(detail.updated_at || detail.created_at) }}</template>
        </div>
      </template>
      <div v-if="detail" class="kb-detail-meta">
        <span v-if="detail.sector_id">板块：{{ sectorName(detail.sector_id) }}</span>
        <span v-else>全项目通用</span>
        <span v-if="detail.needs_review" class="kb-review-badge">待复核</span>
      </div>
      <div v-if="detail?.needs_review && detail.review_note" class="kb-review-note">
        <span class="material-symbols-rounded" aria-hidden="true">info</span>
        <MarkdownView :source="detail.review_note" inline />
      </div>
      <MarkdownView v-if="detail" class="kb-detail-text" :source="detail.text" />
      <template #actions>
        <m3e-button v-if="detail?.needs_review" variant="tonal" @click="markReviewed(detail)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">task_alt</span>
          标为已复核
        </m3e-button>
        <m3e-button variant="text" @click="closeDetail">关闭</m3e-button>
        <m3e-button variant="filled" @click="editFromDetail">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
          编辑
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 添加 / 编辑弹窗 -->
    <AppDialog :open="!!editor" dismissible min-width="480px" max-width="560px" @close="editor = null">
      <template #header>
        <div class="dlg-title">{{ editor?.base ? "编辑知识条目" : "添加知识条目" }}</div>
      </template>
      <div v-if="editor" class="kb-form">
        <m3e-button-group
          class="kb-kind-group"
          variant="connected"
          size="small"
          aria-label="条目分类"
          @change="editor.kind = $event.target.dataset.kind || editor.kind"
        >
          <m3e-button
            v-for="k in ['norm', 'consensus']"
            :key="k"
            variant="tonal"
            size="small"
            toggle
            :data-kind="k"
            :selected="editor.kind === k"
          >
            {{ KINDS[k].label }}
          </m3e-button>
        </m3e-button-group>
        <textarea
          class="form-ta kb-form-text"
          aria-label="条目内容"
          autocomplete="off"
          spellcheck="false"
          rows="5"
          :value="editor.text"
          placeholder="例如：提交前运行全部测试"
          @input="editor.text = $event.target.value"
        ></textarea>
        <m3e-form-field class="kb-sector-field">
          <label slot="label" for="kb-sector-select">所属板块</label>
          <m3e-select
            id="kb-sector-select"
            :value="editor.sectorId"
            @change="editor.sectorId = $event.target.value"
          >
            <m3e-option value="" :selected="editor.sectorId === ''">全项目通用</m3e-option>
            <m3e-option
              v-for="s in sectors"
              :key="s.id"
              :value="s.id"
              :selected="editor.sectorId === s.id"
            >{{ s.name }}（{{ s.dir === "." ? ".\\" : s.dir }}）</m3e-option>
          </m3e-select>
        </m3e-form-field>
        <p v-if="editor.base" class="tiny kb-form-meta">
          来源：{{ sourceLabel(editor.base) }}<template v-if="editor.base.updated_at || editor.base.created_at"> · 更新于 {{ when(editor.base.updated_at || editor.base.created_at) }}</template>
        </p>
      </div>
      <template #actions>
        <m3e-button variant="text" @click="editor = null">取消</m3e-button>
        <m3e-button
          variant="filled"
          :disabled="!editor?.text?.trim() || saving"
          @click="saveEditor"
        >
          <span
            class="material-symbols-rounded"
            slot="icon"
            :class="{ spin: saving }"
            aria-hidden="true"
          >{{ saving ? "progress_activity" : editor?.base ? "save" : "add" }}</span>
          {{ editor?.base ? "保存" : "添加" }}
        </m3e-button>
      </template>
    </AppDialog>

    <!-- 删除确认 -->
    <AppDialog
      :open="!!confirmDel"
      alert
      dismissible
      min-width="420px"
      max-width="460px"
      @close="confirmDel = null"
    >
      <template #header>
        <div class="dlg-title">删除知识条目</div>
      </template>
      <MarkdownView class="del-text" :source="confirmDel ? confirmDel.text : ''" />
      <template #actions>
        <m3e-button variant="text" @click="confirmDel = null">
          <m3e-dialog-action return-value="cancel">取消</m3e-dialog-action>
        </m3e-button>
        <m3e-button variant="filled" @click="doRemove">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">delete</span>
          <m3e-dialog-action return-value="delete">删除</m3e-dialog-action>
        </m3e-button>
      </template>
    </AppDialog>
    </div>
  </m3e-content-pane>
</template>

<style scoped src="./KnowledgeView.css"></style>
