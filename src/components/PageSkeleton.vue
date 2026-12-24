<script setup>
/* 分页面骨架屏：按各页面最终布局用 m3e-skeleton 拼出占位形状（条形文字 / 卡片 / 胶囊 / 头像），
   加载中代替内容渲染，加载完成直接卸载，不会残留或闪烁。 */
defineProps({
  variant: {
    type: String,
    required: true,
    validator: (v) =>
      ["map", "tasks", "branches", "knowledge", "agents", "security", "activity", "settings"].includes(v),
  },
});
</script>

<template>
  <div class="sk" :class="`sk-${variant}`" role="status" aria-busy="true" aria-label="页面加载中">
    <!-- 地图：筛选工具条 + 板块卡片网格 -->
    <template v-if="variant === 'map'">
      <div class="sk-head">
        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 60px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-flex">
          <m3e-skeleton animation="wave">
            <div class="sk-pill" style="width: 82px"></div>
            <div class="sk-pill" style="width: 70px"></div>
            <div class="sk-pill" style="width: 94px"></div>
            <div class="sk-pill" style="width: 62px"></div>
            <div class="sk-pill" style="width: 76px"></div>
          </m3e-skeleton>
          <span class="sk-grow"></span>
          <m3e-skeleton animation="wave">
            <div class="sk-pill" style="width: 108px"></div>
          </m3e-skeleton>
        </div>
      </div>

      <div class="sk-panel sk-atlas">
        <div class="sk-flex">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 148px; height: 24px"></div>
            <div class="sk-bar" style="width: 70px; height: 16px; margin-left: 12px"></div>
          </m3e-skeleton>
          <span class="sk-grow"></span>
          <m3e-skeleton animation="wave">
            <div class="sk-pill" style="width: 76px; height: 28px"></div>
          </m3e-skeleton>
        </div>
        <div class="sk-atlas-group">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 112px; height: 18px"></div>
            <div class="sk-bar" style="width: 26px; height: 16px; margin-left: 8px"></div>
          </m3e-skeleton>
          <div class="sk-grid-cards">
            <m3e-skeleton animation="wave">
              <div v-for="n in 6" :key="`a-${n}`" class="sk-sector-card"></div>
            </m3e-skeleton>
          </div>
        </div>
        <div class="sk-atlas-group">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 96px; height: 18px"></div>
            <div class="sk-bar" style="width: 26px; height: 16px; margin-left: 8px"></div>
          </m3e-skeleton>
          <div class="sk-grid-cards">
            <m3e-skeleton animation="wave">
              <div v-for="n in 3" :key="`b-${n}`" class="sk-sector-card"></div>
            </m3e-skeleton>
          </div>
        </div>
      </div>
    </template>

    <!-- 任务：工具条 + 左列表右详情 -->
    <template v-else-if="variant === 'tasks'">
      <div class="sk-tools">
        <m3e-skeleton animation="wave">
          <div class="sk-pill" style="width: 220px; height: 40px"></div>
          <div class="sk-pill" style="width: 66px; height: 32px"></div>
          <div class="sk-pill" style="width: 78px; height: 32px"></div>
          <div class="sk-pill" style="width: 58px; height: 32px"></div>
          <div class="sk-pill" style="width: 72px; height: 32px"></div>
          <div class="sk-pill" style="width: 108px; height: 36px; margin-left: auto"></div>
        </m3e-skeleton>
      </div>
      <div class="sk-split">
        <div class="sk-card-panel sk-list-panel">
          <m3e-skeleton animation="wave">
            <div v-for="n in 6" :key="`t-${n}`" class="sk-list-row"></div>
          </m3e-skeleton>
        </div>
        <div class="sk-card-panel sk-detail-panel">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 52%; height: 24px"></div>
            <div class="sk-bar" style="width: 34%; height: 16px"></div>
          </m3e-skeleton>
          <div class="sk-flex">
            <m3e-skeleton animation="wave">
              <div class="sk-pill" style="width: 64px; height: 28px"></div>
              <div class="sk-pill" style="width: 78px; height: 28px"></div>
              <div class="sk-pill" style="width: 56px; height: 28px"></div>
              <div class="sk-pill" style="width: 70px; height: 28px"></div>
            </m3e-skeleton>
          </div>
          <m3e-skeleton animation="wave">
            <div class="sk-block" style="height: 168px"></div>
            <div class="sk-bar" style="width: 100%; height: 16px"></div>
            <div class="sk-bar" style="width: 86%; height: 16px"></div>
            <div class="sk-bar" style="width: 64%; height: 16px"></div>
          </m3e-skeleton>
        </div>
      </div>
    </template>

    <!-- 分支：左侧分支列表 + 右侧详情 -->
    <template v-else-if="variant === 'branches'">
      <div class="sk-split sk-split-br">
        <div class="sk-card-panel sk-side-panel">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 68%; height: 20px"></div>
            <div class="sk-bar" style="width: 44%; height: 14px"></div>
            <div class="sk-pill" style="width: 100%; height: 40px"></div>
            <div class="sk-pill" style="width: 100%; height: 28px; border-radius: var(--r-md)"></div>
          </m3e-skeleton>
          <m3e-skeleton animation="wave">
            <div v-for="n in 7" :key="`b-${n}`" class="sk-list-row"></div>
          </m3e-skeleton>
        </div>
        <div class="sk-card-panel sk-detail-panel">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 46%; height: 24px"></div>
            <div class="sk-bar" style="width: 30%; height: 16px"></div>
          </m3e-skeleton>
          <div class="sk-flex">
            <m3e-skeleton animation="wave">
              <div class="sk-pill" style="width: 84px; height: 36px"></div>
              <div class="sk-pill" style="width: 76px; height: 36px"></div>
              <div class="sk-pill" style="width: 64px; height: 36px"></div>
            </m3e-skeleton>
          </div>
          <div class="sk-flex">
            <m3e-skeleton animation="wave">
              <div class="sk-pill" style="width: 58px; height: 28px"></div>
              <div class="sk-pill" style="width: 72px; height: 28px"></div>
              <div class="sk-pill" style="width: 50px; height: 28px"></div>
            </m3e-skeleton>
          </div>
          <m3e-skeleton animation="wave">
            <div class="sk-block" style="height: 150px"></div>
            <div class="sk-bar" style="width: 100%; height: 16px"></div>
            <div class="sk-bar" style="width: 82%; height: 16px"></div>
            <div class="sk-bar" style="width: 58%; height: 16px"></div>
          </m3e-skeleton>
        </div>
      </div>
    </template>

    <!-- 知识库：搜索筛选 + 条目列表 -->
    <template v-else-if="variant === 'knowledge'">
      <div class="sk-card-panel sk-kb-tools">
        <m3e-skeleton animation="wave">
          <div class="sk-pill" style="width: 100%; height: 44px"></div>
        </m3e-skeleton>
        <div class="sk-flex">
          <m3e-skeleton animation="wave">
            <div class="sk-pill" style="width: 72px; height: 30px"></div>
            <div class="sk-pill" style="width: 86px; height: 30px"></div>
            <div class="sk-pill" style="width: 64px; height: 30px"></div>
            <div class="sk-pill" style="width: 92px; height: 30px"></div>
          </m3e-skeleton>
          <span class="sk-grow"></span>
          <m3e-skeleton animation="wave">
            <div class="sk-pill" style="width: 140px; height: 30px"></div>
          </m3e-skeleton>
        </div>
      </div>
      <div class="sk-stack">
        <m3e-skeleton animation="wave">
          <div v-for="n in 6" :key="`k-${n}`" class="sk-kb-item"></div>
        </m3e-skeleton>
      </div>
    </template>

    <!-- Agent：4 张 Agent 卡片 -->
    <template v-else-if="variant === 'agents'">
      <div class="sk-stack">
        <div v-for="n in 4" :key="`ag-${n}`" class="sk-agent-card">
          <m3e-skeleton animation="wave">
            <div class="sk-avatar"></div>
            <div class="sk-bar" style="width: 132px; height: 18px"></div>
            <div class="sk-pill" style="width: 70px; height: 24px"></div>
            <div class="sk-pill" style="width: 88px; height: 24px"></div>
            <span class="sk-grow"></span>
            <div class="sk-pill" style="width: 62px; height: 24px"></div>
            <div class="sk-pill" style="width: 70px; height: 32px"></div>
          </m3e-skeleton>
        </div>
      </div>
    </template>

    <!-- 安全防线（嵌入 Agent 页）：两层卡片 -->
    <template v-else-if="variant === 'security'">
      <div class="sk-stack">
        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 72px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-card-panel">
          <m3e-skeleton animation="wave">
            <div v-for="n in 5" :key="`s1-${n}`" class="sk-short-row"></div>
          </m3e-skeleton>
        </div>
        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 96px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-card-panel">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 100%; height: 18px"></div>
            <div class="sk-bar" style="width: 84%; height: 18px"></div>
            <div class="sk-bar" style="width: 68%; height: 18px"></div>
            <div class="sk-bar" style="width: 76%; height: 18px"></div>
          </m3e-skeleton>
        </div>
      </div>
    </template>

    <!-- 活动（嵌入任务页）：左会话列表 + 右事件详情 -->
    <template v-else-if="variant === 'activity'">
      <div class="sk-split sk-split-act">
        <div class="sk-card-panel sk-list-panel">
          <m3e-skeleton animation="wave">
            <div v-for="n in 6" :key="`ac-${n}`" class="sk-list-row"></div>
          </m3e-skeleton>
        </div>
        <div class="sk-card-panel sk-detail-panel">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 38%; height: 22px"></div>
            <div class="sk-bar" style="width: 26%; height: 16px"></div>
          </m3e-skeleton>
          <m3e-skeleton animation="wave">
            <div v-for="n in 5" :key="`ae-${n}`" class="sk-event-row"></div>
          </m3e-skeleton>
        </div>
      </div>
    </template>

    <!-- 设置：接入 / 行为 / 外观 / Agent / 存储 5 组 -->
    <template v-else-if="variant === 'settings'">
      <div class="sk-stack">
        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 56px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-card-panel">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 100%; height: 6px; border-radius: var(--r-full)"></div>
            <div v-for="n in 4" :key="`st-${n}`" class="sk-short-row"></div>
          </m3e-skeleton>
        </div>

        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 56px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-card-panel">
          <div class="sk-flex">
            <m3e-skeleton animation="wave">
              <div class="sk-bar" style="width: 120px; height: 18px"></div>
              <span class="sk-grow"></span>
              <div class="sk-pill" style="width: 88px; height: 40px"></div>
              <div class="sk-pill" style="width: 64px; height: 32px"></div>
            </m3e-skeleton>
          </div>
        </div>

        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 56px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-card-panel">
          <div class="sk-flex">
            <m3e-skeleton animation="wave">
              <div class="sk-bar" style="width: 90px; height: 18px"></div>
              <span class="sk-grow"></span>
              <div class="sk-pill" style="width: 168px; height: 32px"></div>
            </m3e-skeleton>
          </div>
        </div>

        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 64px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-card-panel">
          <m3e-skeleton animation="wave">
            <div v-for="n in 4" :key="`sa-${n}`" class="sk-short-row"></div>
          </m3e-skeleton>
        </div>

        <m3e-skeleton animation="wave">
          <div class="sk-bar" style="width: 56px; height: 18px"></div>
        </m3e-skeleton>
        <div class="sk-card-panel">
          <m3e-skeleton animation="wave">
            <div class="sk-bar" style="width: 92%; height: 16px"></div>
            <div class="sk-bar" style="width: 76%; height: 16px"></div>
            <div class="sk-bar" style="width: 84%; height: 16px"></div>
            <div class="sk-bar" style="width: 64%; height: 16px"></div>
          </m3e-skeleton>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.sk {
  display: flex;
  flex-direction: column;
  gap: 12px;
  width: 100%;
  min-width: 0;
}

.sk-bar {
  height: 16px;
  border-radius: var(--r-sm);
}

.sk-pill {
  height: 32px;
  border-radius: var(--r-full);
}

.sk-block {
  width: 100%;
  border-radius: var(--r-lg);
}

.sk-flex {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
}

.sk-grow {
  flex: 1 1 auto;
}

.sk-stack {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}

.sk-head {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sk-panel,
.sk-card-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  padding: 16px;
  border-radius: var(--r-2xl);
  background: var(--surface-container-low);
}

.sk-atlas {
  gap: 18px;
  padding: 18px;
  border-radius: var(--r-3xl);
}

.sk-atlas-group {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sk-grid-cards {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
  gap: 12px;
}

.sk-sector-card {
  height: 122px;
  border-radius: var(--r-xl);
}

.sk-tools {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.sk-split {
  display: grid;
  grid-template-columns: clamp(300px, 26%, 340px) minmax(0, 1fr);
  gap: 14px;
  align-items: start;
  min-width: 0;
  min-height: 0;
}

.sk-tasks .sk-split,
.sk-branches .sk-split {
  flex: 1 1 auto;
  align-items: stretch;
  min-height: 420px;
}

.sk-split-br {
  grid-template-columns: 310px minmax(0, 1fr);
}

.sk-split-act {
  grid-template-columns: 260px minmax(0, 1fr);
  align-items: stretch;
  min-height: 420px;
}

.sk-tasks,
.sk-branches {
  flex: 1 1 0;
  min-height: 0;
  height: 100%;
}

.sk-list-panel {
  min-height: 0;
}

.sk-detail-panel {
  min-height: 0;
}

.sk-list-row {
  height: 58px;
  border-radius: var(--r-lg);
}

.sk-agent-card {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
  padding: 14px 16px;
  border-radius: var(--r-2xl);
  background: var(--surface-container-low);
}

.sk-avatar {
  width: 38px;
  height: 38px;
  flex: none;
  border-radius: var(--r-md);
}

.sk-kb-tools {
  gap: 10px;
}

.sk-kb-item {
  height: 84px;
  border-radius: var(--r-lg);
}

.sk-short-row {
  height: 36px;
  border-radius: var(--r-md);
}

.sk-event-row {
  height: 64px;
  border-radius: var(--r-lg);
}

.sk-settings {
  padding-bottom: 24px;
}

@media (max-width: 760px) {
  .sk-split,
  .sk-split-br,
  .sk-split-act {
    grid-template-columns: 1fr;
  }
}
</style>