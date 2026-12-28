<script setup>
import { inject } from "vue";
import AgentLogo from "../AgentLogo.vue";
import StatusChip from "../StatusChip.vue";
import AgentCheckpoints from "./AgentCheckpoints.vue";
import { AGENTS_CTX } from "./agentsContext.js";

const props = defineProps({
  agent: { type: Object, required: true },
});
const s = props.agent;

const ctx = inject(AGENTS_CTX);
const {
  openId,
  running,
  rowBusy,
  restartBusy,
  restartReport,
  customIds,
  acpCatalog,
  toggle,
  runOne,
  refreshOne,
  openConfig,
  openAcpDialog,
  restartProcesses,
  askReset,
  warnText,
  probeModel,
  anyRunning,
  copyWithToast,
  primaryState,
  sourceText,
  versionText,
  AUTH_LABEL,
  AUTH_TONE,
  CHECK_LABEL,
  CHECK_TONE,
  fmt,
} = ctx;
</script>
<template>

<m3e-list-item
  class="agent-item"
  :class="{ open: openId === agent.id }"
  @click="toggle(agent.id)"
>
                        <AgentLogo slot="leading" :agent="s.id" :size="24" />
                        <span class="agent-title">{{ s.display }}</span>
                        <span slot="trailing" class="agent-trailing" @click.stop>
                          <StatusChip :tone="primaryState(s, running[s.id]).tone">
                            <m3e-loading-indicator
                              v-if="running[s.id]"
                              class="chip-loader"
                              variant="contained"
                              aria-hidden="true"
                            ></m3e-loading-indicator>
                            {{ primaryState(s, running[s.id]).text }}
                          </StatusChip>
                          <m3e-button
                            variant="filled"
                            size="extra-small"
                            :disabled="running[s.id] || !s.exists"
                            :title="s.exists ? '运行三项安全探测' : '未安装 CLI，无法自检'"
                            @click.stop="runOne(s)"
                          >
                            <span
                              class="material-symbols-rounded"
                              slot="icon"
                              :class="{ spin: running[s.id] }"
                              aria-hidden="true"
                            >{{ running[s.id] ? "progress_activity" : "fact_check" }}</span>
                            {{ running[s.id] ? "自检中" : "自检" }}
                          </m3e-button>
                          <m3e-icon-button
                            variant="standard"
                            size="small"
                            :aria-label="openId === s.id ? '收起详情' : '展开详情'"
                            :title="openId === s.id ? '收起详情' : '展开详情'"
                            @click.stop="toggle(s.id)"
                          >
                            <span class="material-symbols-rounded" aria-hidden="true">{{
                              openId === s.id ? "expand_less" : "expand_more"
                            }}</span>
                          </m3e-icon-button>
                        </span>

                        <div slot="supporting-text" class="agent-support">
                          <div class="agent-chips">
                            <StatusChip
                              v-if="s.model"
                              class="model-pill"
                              tone="neutral"
                              :title="s.model_note || s.model"
                            >
                              {{ s.model }}
                            </StatusChip>
                            <StatusChip v-else tone="neutral" :title="s.model_note || '尚未探测模型'">
                              模型未探测
                            </StatusChip>
                            <StatusChip v-if="s.exists" tone="neutral" :title="`版本：${versionText(s)}`">
                              {{ versionText(s) }}
                            </StatusChip>
                            <StatusChip v-if="s.exists" tone="neutral" :title="s.bin">
                              {{ sourceText(s) }}
                            </StatusChip>
                            <StatusChip
                              v-if="s.managed === false"
                              tone="neutral"
                              title="仅使用 ACP 协议与 CoLoop 侧板块沙箱"
                            >
                              通用 ACP
                            </StatusChip>
                          </div>
                          <span class="tiny mono agent-path" :title="s.bin">{{ s.bin }}</span>

                          <div v-if="warnText(s)" class="agent-warn">
                            <span class="material-symbols-rounded" aria-hidden="true">warning</span>
                            <span>{{ warnText(s) }}</span>
                          </div>

                          <div
                            v-if="openId === s.id || running[s.id]"
                            class="agent-detail"
                            @click.stop
                          >
                            <p v-if="running[s.id]" class="probing">
                              <m3e-loading-indicator
                                class="probe-loader"
                                variant="contained"
                                aria-hidden="true"
                              ></m3e-loading-indicator>
                              正在自检…（首次约 1–2 分钟）
                            </p>

                            <AgentCheckpoints :agent="s" />

                            <!-- CLI 状态：分段列表条目，与其他详情页保持一致 -->
                            <m3e-list variant="segmented" class="agent-detail-list" aria-label="CLI 状态">
                              <m3e-list-item>
                                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">terminal</span>
                                CLI 状态
                                <div slot="supporting-text" class="agent-actions">
                                  <m3e-button
                                    variant="outlined"
                                    size="extra-small"
                                    :disabled="!!rowBusy[s.id]"
                                    @click="refreshOne(s)"
                                  >
                                    <span
                                      class="material-symbols-rounded"
                                      slot="icon"
                                      :class="{ spin: rowBusy[s.id] }"
                                      aria-hidden="true"
                                    >refresh</span>
                                    刷新
                                  </m3e-button>
                                  <m3e-button variant="text" size="extra-small" @click="openConfig(s)">
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                                    指定 CLI
                                  </m3e-button>
                                  <m3e-button
                                    v-if="customIds.has(s.id)"
                                    variant="text"
                                    size="extra-small"
                                    @click="openAcpDialog(acpCatalog.find((c) => c.source === 'custom' && c.id === s.id))"
                                  >
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">edit</span>
                                    编辑
                                  </m3e-button>
                                  <m3e-button
                                    variant="text"
                                    size="extra-small"
                                    :disabled="!!restartBusy[s.id]"
                                    title="结束残留或冲突的后台进程"
                                    @click="restartProcesses(s)"
                                  >
                                    <span
                                      class="material-symbols-rounded"
                                      slot="icon"
                                      :class="{ spin: restartBusy[s.id] }"
                                      aria-hidden="true"
                                    >{{ restartBusy[s.id] ? "progress_activity" : "restart_alt" }}</span>
                                    {{ restartBusy[s.id] ? "重启中…" : "重启相关进程" }}
                                  </m3e-button>
                                  <m3e-button variant="text" size="extra-small" @click="askReset(s)">
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                                    重置 CLI
                                  </m3e-button>
                                </div>
                              </m3e-list-item>

                              <m3e-list-item>
                                版本
                                <span slot="supporting-text" class="agent-val">
                                  <span v-if="s.version">{{ s.version }}</span>
                                  <span v-else-if="s.exists" class="muted">{{ s.version_error || "未知" }}</span>
                                  <span v-else class="muted">未安装</span>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item>
                                登录 / 环境
                                <span slot="supporting-text" class="agent-val">
                                  <StatusChip :tone="AUTH_TONE[s.auth_state] || 'neutral'">
                                    {{ AUTH_LABEL[s.auth_state] || s.auth_state }}
                                  </StatusChip>
                                  <span class="cli-note">{{ s.auth_detail }}</span>
                                  <m3e-button
                                    v-if="s.login_command && s.auth_state !== 'ok'"
                                    variant="text"
                                    size="extra-small"
                                    @click="copyWithToast(s.login_command, '已复制登录命令')"
                                  >
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_copy</span>
                                    复制登录命令
                                  </m3e-button>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item>
                                最近自检
                                <span slot="supporting-text" class="agent-val">
                                  <StatusChip :tone="CHECK_TONE[s.check_state] || 'neutral'">
                                    {{ CHECK_LABEL[s.check_state] || s.check_state }}
                                  </StatusChip>
                                  <span v-if="s.checked_at" class="cli-note">{{ fmt(s.checked_at) }}</span>
                                  <span v-else class="cli-note">尚未自检</span>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item>
                                登录指引
                                <span slot="supporting-text" class="agent-val">
                                  <span v-if="s.login_command" class="mono login-cmd">{{ s.login_command }}</span>
                                  <span v-if="s.login_hint" class="cli-note">{{ s.login_hint }}</span>
                                  <span v-if="!s.login_command && !s.login_hint" class="cli-note">无需额外操作</span>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item v-if="s.exists">
                                模型
                                <span slot="supporting-text" class="agent-val">
                                  <span v-if="s.model">{{ s.model }}</span>
                                  <span v-else class="muted">尚未探测</span>
                                  <span v-if="s.model_note" class="cli-note">{{ s.model_note }}</span>
                                  <m3e-button
                                    variant="text"
                                    size="extra-small"
                                    :disabled="!!rowBusy[s.id]"
                                    @click="probeModel(s)"
                                  >
                                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">travel_explore</span>
                                    探测模型
                                  </m3e-button>
                                </span>
                              </m3e-list-item>

                              <m3e-list-item v-if="restartReport[s.id]">
                                相关进程
                                <span slot="supporting-text" class="agent-val">
                                  <span>{{ restartReport[s.id].note }}</span>
                                  <span v-if="restartReport[s.id].matched?.length" class="cli-note">
                                    {{ restartReport[s.id].matched.join("、") }}
                                  </span>
                                </span>
                              </m3e-list-item>
                            </m3e-list>

                            <!-- 诊断与建议 -->
                            <m3e-list
                              v-if="s.problem !== 'ok'"
                              variant="segmented"
                              class="agent-detail-list"
                              aria-label="诊断与建议"
                            >
                              <m3e-list-item>
                                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">{{
                                  s.problem === "unchecked"
                                    ? "info"
                                    : s.problem === "not_installed"
                                      ? "download"
                                      : "error"
                                }}</span>
                                {{ s.problem_title }}
                                <div slot="supporting-text" class="agent-block">
                                  <div class="diag-desc">{{ s.problem_detail }}</div>
                                  <div v-if="s.suggestion" class="diag-sug">{{ s.suggestion }}</div>
                                  <div class="agent-actions">
                                    <m3e-button
                                      v-if="s.exists"
                                      variant="filled"
                                      size="extra-small"
                                      :disabled="running[s.id] || anyRunning"
                                      @click="runOne(s, true)"
                                    >
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">{{
                                        running[s.id] ? "progress_activity" : "fact_check"
                                      }}</span>
                                      {{ running[s.id] ? "自检中" : s.check_state === "unchecked" ? "开始自检" : "重新自检" }}
                                    </m3e-button>
                                    <m3e-button
                                      v-if="s.login_command && s.auth_state !== 'ok'"
                                      variant="tonal"
                                      size="extra-small"
                                      @click="copyWithToast(s.login_command, '已复制登录命令')"
                                    >
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_copy</span>
                                      复制登录命令
                                    </m3e-button>
                                    <m3e-button variant="text" size="extra-small" @click="openConfig(s)">
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                                      {{ s.exists ? "更换 CLI" : "指定 CLI" }}
                                    </m3e-button>
                                    <m3e-button
                                      v-if="s.check_state !== 'unchecked' || s.custom_bin"
                                      variant="text"
                                      size="extra-small"
                                      @click="askReset(s)"
                                    >
                                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                                      重置 CLI
                                    </m3e-button>
                                  </div>
                                </div>
                              </m3e-list-item>
                            </m3e-list>

                            <!-- 三项探测明细 -->
                            <m3e-list v-if="s.check" variant="segmented" class="agent-detail-list" aria-label="三项探测明细">
                              <m3e-list-item>
                                <span slot="leading" class="material-symbols-rounded" aria-hidden="true">fact_check</span>
                                三项探测明细
                                <span slot="trailing" class="tiny">{{ fmt(s.checked_at) }}</span>
                                <div slot="supporting-text" class="agent-block">
                                  <div v-for="p in s.check.probes" :key="p.name" class="probe-row">
                                    <span
                                      class="material-symbols-rounded probe-ic"
                                      :class="p.passed ? 'ok' : 'bad'"
                                      aria-hidden="true"
                                    >{{ p.passed ? "check_circle" : "cancel" }}</span>
                                    <div class="probe-text">
                                      <div class="pname">
                                        {{ p.name }}
                                        <StatusChip :tone="p.passed ? 'ok' : 'bad'">{{ p.passed ? "通过" : "未通过" }}</StatusChip>
                                      </div>
                                      <div class="pdetail">{{ p.detail }}</div>
                                    </div>
                                  </div>
                                  <p v-if="s.expired" class="tiny expired-note">已过期（超过 7 天），请重新自检</p>
                                </div>
                              </m3e-list-item>
                            </m3e-list>
                            <p
                              v-else-if="!running[s.id] && s.problem !== 'unchecked' && s.problem !== 'ok'"
                              class="quiet small"
                            >
                              暂无自检记录
                            </p>
                          </div>
                        </div>
                      </m3e-list-item>
</template>

<style scoped src="./AgentCard.css"></style>
