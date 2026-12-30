<script setup>
import { computed } from "vue";
import opencodeLight from "../assets/logos/opencode-light.svg";
import opencodeDark from "../assets/logos/opencode-dark.svg";
import workbuddy from "../assets/logos/workbuddy.svg";
import deepseek from "../assets/logos/deepseek.svg";
import doubao from "../assets/logos/doubao.svg";
import claudeAgent from "../assets/logos/claude-agent.svg";
import codexLight from "../assets/logos/codex-light.svg";
import codexDark from "../assets/logos/codex-dark.svg";
import antigravity from "../assets/logos/antigravity.svg";
import copilotLight from "../assets/logos/copilot-light.svg";
import copilotDark from "../assets/logos/copilot-dark.svg";
import cursorLight from "../assets/logos/cursor-light.svg";
import cursorDark from "../assets/logos/cursor-dark.svg";
import qwenCode from "../assets/logos/qwen-code.svg";
import kimi from "../assets/logos/kimi.png";
import glm from "../assets/logos/glm.svg";
import minimaxCode from "../assets/logos/minimax-code.png";
import clineLight from "../assets/logos/cline-light.svg";
import clineDark from "../assets/logos/cline-dark.svg";
import kilo from "../assets/logos/kilo.svg";
import kiro from "../assets/logos/kiro.svg";
import auggieLight from "../assets/logos/auggie-light.svg";
import auggieDark from "../assets/logos/auggie-dark.svg";
import amp from "../assets/logos/amp.svg";
import gooseLight from "../assets/logos/goose-light.png";
import gooseDark from "../assets/logos/goose-dark.png";
import junie from "../assets/logos/junie.svg";
import qoder from "../assets/logos/qoder.svg";

const props = defineProps({
  agent: { type: String, default: "" },
  size: { type: Number, default: 18 },
});

// 与后端 AgentId::all() 的 4 个受管平台 + 17 个内置通用 ACP 平台一一对应
const LOGOS = {
  opencode: { light: opencodeLight, dark: opencodeDark },
  workbuddy: { light: workbuddy },
  dsh: { light: deepseek },
  doubao: { light: doubao },
  "claude-agent": { light: claudeAgent },
  codex: { light: codexLight, dark: codexDark },
  antigravity: { light: antigravity },
  copilot: { light: copilotLight, dark: copilotDark },
  cursor: { light: cursorLight, dark: cursorDark },
  "qwen-code": { light: qwenCode, dark: qwenCode, boostDark: true },
  kimi: { light: kimi },
  glm: { light: glm },
  "minimax-code": { light: minimaxCode },
  cline: { light: clineLight, dark: clineDark },
  kilo: { light: kilo },
  kiro: { light: kiro },
  auggie: { light: auggieLight, dark: auggieDark },
  amp: { light: amp },
  goose: { light: gooseLight, dark: gooseDark },
  junie: { light: junie },
  qoder: { light: qoder },
};

// 知识库平台探测返回的平台 id 使用 claude
const AGENT_ALIASES = {
  claude: "claude-agent",
};

const logo = computed(() => {
  const raw = (props.agent || "").trim().toLowerCase();
  const id = Object.prototype.hasOwnProperty.call(AGENT_ALIASES, raw) ? AGENT_ALIASES[raw] : raw;
  return Object.prototype.hasOwnProperty.call(LOGOS, id) ? LOGOS[id] : null;
});
</script>

<template>
  <span class="alogo" :style="{ width: size + 'px', height: size + 'px' }" aria-hidden="true">
    <template v-if="logo && logo.dark">
      <img class="only-light" :src="logo.light" alt="" />
      <img class="only-dark" :class="{ boost: logo.boostDark }" :src="logo.dark" alt="" />
    </template>
    <img v-else-if="logo" :src="logo.light" alt="" />
    <span v-else class="alogo-fallback">{{ (agent || "?").slice(0, 1).toUpperCase() }}</span>
  </span>
</template>

<style scoped>
.alogo {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  overflow: hidden;
}

.alogo img {
  width: 100%;
  height: 100%;
  object-fit: contain;
  display: block;
  pointer-events: none;
}

.alogo img.only-dark {
  display: none;
}

:global(html[data-theme="dark"] .alogo img.only-light) {
  display: none;
}
:global(html[data-theme="dark"] .alogo img.only-dark) {
  display: block;
}
:global(html[data-theme="dark"] .alogo img.boost) {
  filter: brightness(1.55);
}

.alogo-fallback {
  font-size: 11px;
  font-weight: 700;
  color: var(--on-surface-variant);
}
</style>