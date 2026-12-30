<script setup>
import { provide } from "vue";
import SecurityView from "./SecurityView.vue";
import UsageSummary from "./UsageSummary.vue";
import PageHeader from "./PageHeader.vue";
import PageFab from "./PageFab.vue";
import PageSkeleton from "./PageSkeleton.vue";
import EmptyState from "./EmptyState.vue";
import SetupGuideDialog from "./SetupGuideDialog.vue";
import AgentCard from "./agents/AgentCard.vue";
import AgentAcpDialog from "./agents/AgentAcpDialog.vue";
import AgentConfigDialog from "./agents/AgentConfigDialog.vue";
import AgentResetDialog from "./agents/AgentResetDialog.vue";
import { AGENTS_CTX } from "./agents/agentsContext.js";
import { useAgentsView } from "../composables/useAgentsView.js";

const page = useAgentsView();
provide(AGENTS_CTX, page);

const {
  AGENT_PAGES,
  activePage,
  detailPanelRef,
  items,
  loading,
  refreshing,
  guideOpen,
  securityRef,
  readyCount,
  anyBusy,
  anyRunning,
  showUninstalled,
  uninstalledCount,
  groups,
  refreshActive,
  runAll,
  openAcpDialog,
  refresh,
} = page;
</script>

<template>
  <m3e-content-pane class="page agents-page fixed-layout">
    <div class="agents-body">
      <PageHeader title="Agent" />

      <PageFab v-if="activePage !== 'usage' && !(activePage === 'agents' && loading && !items.length)">
        <m3e-fab
          variant="secondary-container"
          size="small"
          :disabled="refreshing || loading"
          :aria-label="refreshing || loading ? '刷新中' : '刷新'"
          :title="refreshing || loading ? '刷新中' : activePage === 'security' ? '刷新安全策略' : '刷新 Agent 状态'"
          @click="refreshActive"
        >
          <span
            class="material-symbols-rounded"
            :class="{ spin: refreshing || loading }"
            aria-hidden="true"
          >{{ refreshing || loading ? "progress_activity" : "refresh" }}</span>
        </m3e-fab>
      </PageFab>

      <div class="split agents-split">
        <!-- 左侧：三个分类导航（沿用设置页 / 知识库页的 segmented list） -->
        <div class="list agents-nav">
          <m3e-selection-list
            variant="segmented"
            hide-selection-indicator
            class="agents-nav-list"
            aria-label="Agent 分类"
            @change="activePage = $event.target.value || activePage"
          >
            <m3e-list-option
              v-for="page in AGENT_PAGES"
              :key="page.id"
              :value="page.id"
              :selected="activePage === page.id"
              class="nav-item"
              :aria-current="activePage === page.id ? 'page' : undefined"
            >
              <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{ page.icon }}</span>
              {{ page.label }}
            </m3e-list-option>
          </m3e-selection-list>
        </div>

        <!-- 右侧：当前分类内容 -->
        <div class="detail-col">
          <m3e-card class="detail">
            <div ref="detailPanelRef" class="detail-panel agents-panel">
              <!-- 用量 -->
              <div v-if="activePage === 'usage'" class="agents-pane">
                <UsageSummary />
              </div>

              <!-- Agent 列表 -->
              <div v-if="activePage === 'agents'" class="agents-pane">
                <PageSkeleton v-if="loading && !items.length" variant="agents" />

                <EmptyState
                  v-else-if="!loading && !items.length"
                  icon="smart_toy"
                  title="未检测到 Agent"
                >
                  <m3e-button variant="tonal" size="small" @click="guideOpen = true">打开配置向导</m3e-button>
                  <m3e-button variant="text" size="small" @click="openAcpDialog()">添加 ACP</m3e-button>
                </EmptyState>

                <div v-else class="agents-stack">
                  <m3e-list variant="segmented" aria-label="Agent 管理">
                    <m3e-list-item>
                      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
                      Agent 管理
                      <span slot="supporting-text">已就绪 {{ readyCount }} / 共 {{ items.length }} 个</span>
                      <m3e-button slot="trailing" variant="filled" size="small" @click="openAcpDialog()">
                        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">add</span>
                        添加 ACP
                      </m3e-button>
                    </m3e-list-item>
                    <m3e-list-item>
                      <div class="row action-row">
                        <m3e-button
                          variant="tonal"
                          size="small"
                          :disabled="anyBusy"
                          :title="anyRunning ? '自检中' : '全部自检'"
                          @click="runAll"
                        >
                          <span
                            class="material-symbols-rounded"
                            slot="icon"
                            :class="{ spin: anyRunning }"
                            aria-hidden="true"
                          >{{ anyRunning ? "progress_activity" : "health_and_safety" }}</span>
                          {{ anyRunning ? "自检中" : "全部自检" }}
                        </m3e-button>
                        <m3e-button variant="tonal" size="small" @click="guideOpen = true">
                          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">rocket_launch</span>
                          配置向导
                        </m3e-button>
                      </div>
                    </m3e-list-item>
                  </m3e-list>

                  <m3e-list
                    v-if="items.length && !readyCount"
                    variant="segmented"
                    aria-label="首次配置"
                  >
                    <m3e-list-item>
                      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">rocket_launch</span>
                      三步完成首次配置
                      <m3e-button slot="trailing" variant="filled" size="small" @click="guideOpen = true">
                        开始配置
                      </m3e-button>
                      <span slot="supporting-text">
                        检测或指定 CLI → 登录 / 配置密钥 → 通过安全自检
                      </span>
                    </m3e-list-item>
                  </m3e-list>

                  <template v-for="g in groups" :key="g.key">
                    <div class="group-head">
                      <span class="group-title">{{ g.title }}</span>
                      <span class="grow"></span>
                      <span class="tiny">{{ g.items.length }}</span>
                    </div>
                    <m3e-accordion multi class="agent-accordion" :aria-label="g.title">
                      <AgentCard v-for="s in g.items" :key="s.id" :agent="s" />
                    </m3e-accordion>
                  </template>

                  <div v-if="uninstalledCount" class="group-more">
                    <m3e-button variant="text" size="small" @click="showUninstalled = !showUninstalled">
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                        showUninstalled ? "expand_less" : "expand_more"
                      }}</span>
                      {{ showUninstalled ? `收起未安装（${uninstalledCount}）` : `显示未安装（${uninstalledCount}）` }}
                    </m3e-button>
                  </div>
                </div>
              </div>

              <!-- 安全策略 -->
              <div v-if="activePage === 'security'" class="agents-pane">
                <SecurityView ref="securityRef" embedded />
              </div>
            </div>
          </m3e-card>
        </div>
      </div>
      <AgentAcpDialog />
      <AgentConfigDialog />
      <AgentResetDialog />
      <SetupGuideDialog
        :open="guideOpen"
        @close="guideOpen = false"
        @changed="refresh({ silent: true })"
      />
    </div>
  </m3e-content-pane>
</template>

<style scoped src="./AgentsView.css"></style>
