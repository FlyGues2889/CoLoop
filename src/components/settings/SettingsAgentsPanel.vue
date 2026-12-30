<script setup>
import AgentLogo from "../AgentLogo.vue";
import StatusChip from "../StatusChip.vue";
import MetaList from "../MetaList.vue";
import EmptyState from "../EmptyState.vue";

/* 设置页「Agent」分组：AI 补全选择 + 本机 CLI 检测列表。 */
defineProps({
  agents: { type: Array, default: () => [] },
  installedCount: { type: Number, default: 0 },
  aiAgentValue: { type: String, default: "__auto__" },
  ddReady: { type: Boolean, default: false },
});

const emit = defineEmits(["pick-ai-agent", "open-guide", "go-agents"]);
</script>

<template>
  <m3e-list variant="segmented" aria-label="AI 补全">
    <m3e-list-item>
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">auto_awesome</span>
      AI 补全 Agent
      <span slot="supporting-text">用于任务辅助草拟与补全，默认自动挑选可用平台</span>
    </m3e-list-item>
    <m3e-list-item>
      <div class="ai-agent-control">
        <m3e-dropdown
          label="AI 补全 Agent"
          hide-label
          hide-subscript="always"
          :value="aiAgentValue"
          @change="emit('pick-ai-agent', $event.target.value)"
        >
          <template v-if="ddReady">
            <m3e-option value="__auto__">自动选择</m3e-option>
            <m3e-option
              v-for="a in agents"
              :key="a.id"
              :value="a.id"
              :disabled="!a.exists"
            >{{ a.display }}{{ a.exists ? "" : "（未安装）" }}</m3e-option>
          </template>
        </m3e-dropdown>
      </div>
    </m3e-list-item>
  </m3e-list>

  <m3e-list variant="segmented" aria-label="CLI 检测">
    <m3e-list-item>
      <span slot="leading" class="material-symbols-rounded" aria-hidden="true">smart_toy</span>
      本机 CLI 检测
      <span slot="supporting-text">已安装 {{ installedCount }} / {{ agents.length }}</span>
      <m3e-button slot="trailing" variant="tonal" size="small" @click="emit('go-agents')">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">open_in_new</span>
        管理 Agent
      </m3e-button>
    </m3e-list-item>

    <template v-if="agents.length">
      <m3e-list-item v-for="a in agents" :key="a.id">
        <AgentLogo slot="leading" :agent="a.id" :size="24" />
        {{ a.display }}
        <StatusChip
          slot="trailing"
          plain
          :tone="a.exists ? 'ok' : 'bad'"
          :icon="a.exists ? 'check_circle' : 'cancel'"
        >{{ a.exists ? "已安装" : "未安装" }}</StatusChip>
        <MetaList
          slot="supporting-text"
          :items="[
            ...(a.model ? [{ k: '模型', v: a.model }] : []),
            { k: '可执行', v: a.bin || '—', mono: true },
            { k: '参数', v: (a.args || []).join(' ') || '—', mono: true },
          ]"
        />
      </m3e-list-item>
    </template>

    <m3e-list-item v-else>
      <EmptyState icon="smart_toy" title="未检测到 Agent">
        <m3e-button variant="tonal" size="small" @click="emit('open-guide')">打开配置向导</m3e-button>
        <m3e-button variant="text" size="small" @click="emit('go-agents')">去 Agent 页</m3e-button>
      </EmptyState>
    </m3e-list-item>
  </m3e-list>
</template>

<style scoped>
m3e-list {
  flex: none;
  overflow: visible;
}

.ai-agent-control {
  max-width: 320px;
}
</style>
