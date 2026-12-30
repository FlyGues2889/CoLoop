<script setup>
import AppDialog from "./AppDialog.vue";
import AgentLogo from "./AgentLogo.vue";
import StatusChip from "./StatusChip.vue";
import DetailNotice from "./DetailNotice.vue";
import { useSetupGuide } from "../composables/useSetupGuide.js";

const props = defineProps({ open: { type: Boolean, default: false } });
const emit = defineEmits(["close", "changed"]);

const {
  step,
  loading,
  running,
  refreshing,
  checkingAll,
  editingId,
  editBin,
  editArgs,
  editSaving,
  installId,
  installDir,
  installing,
  anyInstalling,
  resetId,
  resetting,
  installed,
  showAll,
  visibleItems,
  hiddenCount,
  readyCount,
  anyRunning,
  fmt,
  reloadOne,
  refreshAll,
  runCheck,
  runAll,
  startEdit,
  cancelEdit,
  startInstall,
  cancelInstall,
  runInstall,
  browseCli,
  saveOverride,
  doReset,
  close,
  finishReady,
  goStep,
  setStep,
  setEditBin,
  setEditArgs,
  setInstallDir,
  setResetId,
  toggleShowAll,
  AUTH_LABEL,
  AUTH_TONE,
  copyWithToast,
  primaryState,
  sourceText,
  versionText,
} = useSetupGuide(props, emit);
</script>

<template>
  <AppDialog :open="open" dismissible max-width="720px" @close="close">
    <template #header>
      <div class="guide-head">
        <div>
          <div class="dlg-title">配置向导</div>
        </div>
      </div>
    </template>

    <div class="guide-body">
      <!-- 步骤条 -->
      <nav class="stepper" aria-label="配置步骤">
        <m3e-button-group
          class="st-group"
          variant="connected"
          size="small"
          aria-label="配置步骤"
          @change="goStep(Number($event.target.dataset.step))"
        >
          <m3e-button
            variant="tonal"
            size="small"
            toggle
            data-step="1"
            :selected="step === 1"
            :aria-label="`第 1 步：检测 CLI${installed.length > 0 ? '（已完成）' : ''}`"
          >
            <span
              slot="icon"
              class="st-no"
              :class="{ done: installed.length > 0 }"
              aria-hidden="true"
            >
              <span v-if="installed.length > 0" class="material-symbols-rounded">check</span>
              <template v-else>1</template>
            </span>
            检测 CLI
          </m3e-button>
          <m3e-button
            variant="tonal"
            size="small"
            toggle
            data-step="2"
            :selected="step === 2"
            :disabled="!installed.length"
            :aria-label="`第 2 步：登录与连接${installed.length > 0 && installed.every((x) => x.auth_state === 'ok') ? '（已完成）' : ''}`"
          >
            <span
              slot="icon"
              class="st-no"
              :class="{ done: installed.length > 0 && installed.every((x) => x.auth_state === 'ok') }"
              aria-hidden="true"
            >
              <span
                v-if="installed.length > 0 && installed.every((x) => x.auth_state === 'ok')"
                class="material-symbols-rounded"
              >check</span>
              <template v-else>2</template>
            </span>
            登录与连接
          </m3e-button>
          <m3e-button
            variant="tonal"
            size="small"
            toggle
            data-step="3"
            :selected="step === 3"
            :disabled="!installed.length"
            :aria-label="`第 3 步：安全自检${readyCount > 0 ? '（已完成）' : ''}`"
          >
            <span slot="icon" class="st-no" :class="{ done: readyCount > 0 }" aria-hidden="true">
              <span v-if="readyCount > 0" class="material-symbols-rounded">check</span>
              <template v-else>3</template>
            </span>
            安全自检
          </m3e-button>
        </m3e-button-group>
      </nav>

      <p v-if="loading" class="quiet">正在检查本机 CLI…</p>

      <template v-else>
        <!-- 第 1 步：检测 / 指定 CLI -->
        <section v-if="step === 1" class="step-body">
          <p class="lead">
            通过 ACP 调用本机 CLI；未检测到时手动指定可执行文件。
          </p>
          <div v-for="s in visibleItems" :key="s.id" class="row-card" :class="{ missing: !s.exists }">
            <div class="row-main">
              <span class="glyph" aria-hidden="true"><AgentLogo :agent="s.id" :size="22" /></span>
              <div class="row-text grow">
                <div class="row-title">
                  <b>{{ s.display }}</b>
                  <StatusChip :tone="s.exists ? 'ok' : 'warn'">{{ s.exists ? "已找到" : "未找到" }}</StatusChip>
                  <StatusChip v-if="s.exists" tone="neutral">{{ versionText(s) }}</StatusChip>
                  <StatusChip v-if="s.exists" tone="neutral" :title="s.bin">{{ sourceText(s) }}</StatusChip>
                </div>
                <div class="mono row-path" :title="s.bin">{{ s.exists ? s.bin : `默认查找位置：${s.default_bin}` }}</div>
                <div v-if="!s.exists" class="row-hint">
                  {{
                    s.can_install
                      ? "可点击「安装」一键安装，或手动指定可执行文件后刷新检测。"
                      : "安装或手动指定可执行文件后刷新检测。"
                  }}
                </div>
              </div>
              <div class="row-actions">
                <m3e-button
                  v-if="!s.exists && s.can_install"
                  variant="filled"
                  size="extra-small"
                  :disabled="installing[s.id]"
                  @click="startInstall(s)"
                >
                  <span class="material-symbols-rounded" slot="icon" :class="{ spin: installing[s.id] }" aria-hidden="true">{{
                    installing[s.id] ? "progress_activity" : "download"
                  }}</span>
                  {{ installing[s.id] ? "安装中…" : "安装" }}
                </m3e-button>
                <m3e-button variant="tonal" size="extra-small" :disabled="installing[s.id]" @click="startEdit(s)">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                  指定 CLI
                </m3e-button>
                <m3e-button variant="text" size="extra-small" :disabled="installing[s.id]" @click="reloadOne(s.id)">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">refresh</span>
                  刷新
                </m3e-button>
              </div>
            </div>

            <!-- 内联安装 CLI（白名单支持的平台） -->
            <div v-if="installId === s.id" class="edit-box">
              <p v-if="s.install_hint" class="row-hint">{{ s.install_hint }}</p>
              <div v-if="s.install_command" class="cmd-row">
                <code class="login-cmd">{{ s.install_command }}</code>
                <m3e-button variant="text" size="extra-small" @click="copyWithToast(s.install_command, '已复制安装命令')">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_copy</span>
                  复制
                </m3e-button>
              </div>
              <m3e-text-field
                v-if="s.install_supports_dir"
                label="安装目录（可选，留空使用默认目录）"
                hide-label
                variant="filled"
                autocomplete="off"
                spellcheck="false"
                :value="installDir"
                placeholder="可选目录，如 D:\cli\..."
                @input="setInstallDir($event.target.value)"
              ></m3e-text-field>
              <p v-else class="row-hint">将按官方默认位置安装。</p>
              <div class="edit-actions">
                <span class="grow"></span>
                <m3e-button variant="text" size="extra-small" :disabled="installing[s.id]" @click="cancelInstall">取消</m3e-button>
                <m3e-button variant="filled" size="extra-small" :disabled="installing[s.id]" @click="runInstall(s)">
                  {{ installing[s.id] ? "安装中…" : "开始安装" }}
                </m3e-button>
              </div>
            </div>

            <!-- 内联指定 CLI -->
            <div v-if="editingId === s.id" class="edit-box">
              <div class="edit-row">
                <m3e-text-field
                  class="grow"
                  label="可执行文件路径"
                  hide-label
                  variant="filled"
                  autocomplete="off"
                  spellcheck="false"
                  :value="editBin"
                  :placeholder="s.default_bin"
                  @input="setEditBin($event.target.value)"
                ></m3e-text-field>
                <m3e-button variant="tonal" size="extra-small" @click="browseCli">
                  <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                  浏览
                </m3e-button>
              </div>
              <m3e-text-field
                label="启动参数（空格分隔）"
                hide-label
                variant="filled"
                autocomplete="off"
                spellcheck="false"
                :value="editArgs"
                :placeholder="s.default_args.join(' ') || '默认参数'"
                @input="setEditArgs($event.target.value)"
              ></m3e-text-field>
              <p class="row-hint">
                路径留空并保存可恢复自动检测，同时清除旧自检记录。
              </p>
              <div class="edit-actions">
                <m3e-button variant="text" size="extra-small" :disabled="editSaving" @click="saveOverride(true)">
                  恢复自动检测
                </m3e-button>
                <span class="grow"></span>
                <m3e-button variant="text" size="extra-small" :disabled="editSaving" @click="cancelEdit">取消</m3e-button>
                <m3e-button variant="filled" size="extra-small" :disabled="editSaving" @click="saveOverride(false)">
                  {{ editSaving ? "保存中…" : "保存" }}
                </m3e-button>
              </div>
            </div>
          </div>
          <div v-if="hiddenCount" class="step-more">
            <button class="chip-btn" :class="{ on: showAll }" @click="toggleShowAll">
              <span class="material-symbols-rounded" aria-hidden="true">{{ showAll ? "expand_less" : "expand_more" }}</span>
              {{ showAll ? `收起未安装的 ${hiddenCount} 个通用 ACP` : `显示其余 ${hiddenCount} 个通用 ACP（支持一键安装）` }}
            </button>
          </div>
        </section>

        <!-- 第 2 步：登录与连接 -->
        <section v-else-if="step === 2" class="step-body">
          <p class="lead">
            确认 CLI 已登录或配置所需密钥，完成后刷新状态。
          </p>
          <div v-for="s in visibleItems.filter((x) => x.exists)" :key="s.id" class="row-card">
            <div class="row-main">
              <span class="glyph" aria-hidden="true"><AgentLogo :agent="s.id" :size="22" /></span>
              <div class="row-text grow">
                <div class="row-title">
                  <b>{{ s.display }}</b>
                  <StatusChip :tone="AUTH_TONE[s.auth_state] || 'neutral'">
                    {{ AUTH_LABEL[s.auth_state] || s.auth_state }}
                  </StatusChip>
                </div>
                <div class="row-hint strong">{{ s.auth_detail }}</div>
                <div v-if="s.login_command" class="cmd-row">
                  <code class="login-cmd">{{ s.login_command }}</code>
                  <m3e-button variant="text" size="extra-small" @click="copyWithToast(s.login_command, '已复制登录命令')">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_copy</span>
                    复制
                  </m3e-button>
                </div>
                <div v-if="s.login_hint" class="row-hint">{{ s.login_hint }}</div>
              </div>
            </div>
          </div>
          <p v-if="!installed.length" class="quiet">暂未检测到已安装的 CLI，请先完成第 1 步。</p>
        </section>

        <!-- 第 3 步：安全自检 -->
        <section v-else class="step-body">
          <p class="lead">
            验证权限回调、防篡改与绕过防护；通过后方可派发，结果 7 天内有效。
          </p>
          <DetailNotice
            v-if="readyCount > 0"
            tone="ok"
            icon="verified_user"
            :title="`${readyCount} 个 Agent 已通过自检，可开始派发任务`"
          />
          <div v-for="s in visibleItems.filter((x) => x.exists)" :key="s.id" class="row-card">
            <div class="row-main">
              <span class="glyph" aria-hidden="true"><AgentLogo :agent="s.id" :size="22" /></span>
              <div class="row-text grow">
                <div class="row-title">
                  <b>{{ s.display }}</b>
                  <StatusChip :tone="primaryState(s, running[s.id]).tone">
                    <m3e-loading-indicator
                      v-if="running[s.id]"
                      class="chip-loader"
                      variant="contained"
                      aria-hidden="true"
                    ></m3e-loading-indicator>
                    {{ primaryState(s, running[s.id]).text }}
                  </StatusChip>
                  <span v-if="s.checked_at" class="tiny muted">最近 {{ fmt(s.checked_at) }}</span>
                </div>

                <div v-if="s.problem !== 'ok' && s.problem !== 'unchecked'" class="diag-mini" :class="'diag-' + s.problem">
                  <b>{{ s.problem_title }}</b>
                  <span>{{ s.problem_detail }}</span>
                  <span v-if="s.suggestion" class="diag-sug">{{ s.suggestion }}</span>
                </div>
                <div v-else-if="s.problem === 'unchecked'" class="row-hint">尚未自检</div>
                <div v-else class="row-hint">全部通过，可派发任务</div>

                <div v-if="s.warnings?.length" class="row-warn">
                  <span class="material-symbols-rounded" aria-hidden="true">warning</span>
                  {{ s.warnings[0] }}
                </div>

                <div class="mini-actions">
                  <m3e-button
                    v-if="s.login_command && s.auth_state !== 'ok'"
                    variant="text"
                    size="extra-small"
                    @click="copyWithToast(s.login_command, '已复制登录命令')"
                  >
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_copy</span>
                    复制登录命令
                  </m3e-button>
                  <m3e-button variant="text" size="extra-small" @click="startEdit(s)">
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                    更换 CLI
                  </m3e-button>
                  <template v-if="resetId === s.id">
                    <span class="tiny">{{
                      s.id === "workbuddy"
                        ? "清除自检记录与缓存？（不退出 WorkBuddy 登录）"
                        : "退出登录并清除自检与缓存？"
                    }}</span>
                    <m3e-button variant="text" size="extra-small" :disabled="resetting" @click="resetId = ''">取消</m3e-button>
                    <m3e-button variant="filled" size="extra-small" :disabled="resetting" @click="doReset(s)">
                      {{ resetting ? "重置中…" : s.id === "workbuddy" ? "确认重置" : "退出登录并重置" }}
                    </m3e-button>
                  </template>
                  <m3e-button
                    v-else-if="s.check_state !== 'unchecked' || s.custom_bin"
                    variant="text"
                    size="extra-small"
                    @click="setResetId(s.id)"
                  >
                    <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
                    重置 CLI
                  </m3e-button>
                </div>

                <!-- 复用第 1 步的编辑框 -->
                <div v-if="editingId === s.id" class="edit-box">
                  <m3e-text-field
                    label="可执行文件路径"
                    hide-label
                    variant="filled"
                    autocomplete="off"
                    spellcheck="false"
                    :value="editBin"
                    :placeholder="s.default_bin"
                    @input="setEditBin($event.target.value)"
                  ></m3e-text-field>
                  <div class="edit-row">
                    <m3e-text-field
                      class="grow"
                      label="启动参数（空格分隔）"
                      hide-label
                      variant="filled"
                      autocomplete="off"
                      spellcheck="false"
                      :value="editArgs"
                      :placeholder="s.default_args.join(' ') || '默认参数'"
                      @input="setEditArgs($event.target.value)"
                    ></m3e-text-field>
                    <m3e-button variant="tonal" size="extra-small" @click="browseCli">
                      <span class="material-symbols-rounded" slot="icon" aria-hidden="true">folder_open</span>
                      浏览
                    </m3e-button>
                  </div>
                  <div class="edit-actions">
                    <m3e-button variant="text" size="extra-small" :disabled="editSaving" @click="saveOverride(true)">恢复自动检测</m3e-button>
                    <span class="grow"></span>
                    <m3e-button variant="text" size="extra-small" :disabled="editSaving" @click="cancelEdit">取消</m3e-button>
                    <m3e-button variant="filled" size="extra-small" :disabled="editSaving" @click="saveOverride(false)">
                      {{ editSaving ? "保存中…" : "保存" }}
                    </m3e-button>
                  </div>
                </div>
              </div>
              <div class="row-actions">
                <m3e-button
                  variant="filled"
                  size="extra-small"
                  :disabled="running[s.id] || checkingAll"
                  @click="runCheck(s)"
                >
                  <span class="material-symbols-rounded" slot="icon" :class="{ spin: running[s.id] }" aria-hidden="true">{{
                    running[s.id] ? "progress_activity" : "fact_check"
                  }}</span>
                  {{ running[s.id] ? "自检中" : s.check_state === "unchecked" ? "自检" : "重试" }}
                </m3e-button>
              </div>
            </div>
          </div>
          <p v-if="!installed.length" class="quiet">暂未检测到已安装的 CLI，请先完成第 1 步。</p>
        </section>
      </template>
    </div>

    <template #actions>
      <m3e-button variant="text" :disabled="checkingAll || anyRunning || anyInstalling" @click="close">稍后配置</m3e-button>
      <span class="grow"></span>
      <template v-if="step === 1">
        <m3e-button variant="text" :disabled="refreshing" @click="refreshAll">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: refreshing }" aria-hidden="true">refresh</span>
          {{ refreshing ? "刷新中…" : "刷新检测" }}
        </m3e-button>
        <m3e-button variant="filled" :disabled="!installed.length" @click="setStep(2)">
          下一步
        </m3e-button>
      </template>
      <template v-else-if="step === 2">
        <m3e-button variant="text" @click="setStep(1)">上一步</m3e-button>
        <m3e-button variant="text" :disabled="refreshing" @click="refreshAll">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: refreshing }" aria-hidden="true">refresh</span>
          {{ refreshing ? "刷新中…" : "刷新状态" }}
        </m3e-button>
        <m3e-button variant="filled" :disabled="!installed.length" @click="setStep(3)">下一步</m3e-button>
      </template>
      <template v-else>
        <m3e-button variant="text" :disabled="anyRunning || checkingAll" @click="setStep(2)">上一步</m3e-button>
        <m3e-button variant="tonal" :disabled="!installed.length || anyRunning || checkingAll" @click="runAll">
          <span class="material-symbols-rounded" slot="icon" :class="{ spin: checkingAll || anyRunning }" aria-hidden="true">{{
            checkingAll || anyRunning ? "progress_activity" : "health_and_safety"
          }}</span>
          {{ checkingAll || anyRunning ? "自检中…" : "全部自检" }}
        </m3e-button>
        <m3e-button variant="filled" :disabled="readyCount === 0 || anyRunning || checkingAll" @click="finishReady">
          完成
        </m3e-button>
      </template>
    </template>
  </AppDialog>
</template>

<style scoped>
.dlg-title {
  font-size: 24px;
  line-height: 32px;
  font-weight: 600;
}

.dlg-sub {
  margin-top: 2px;
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface-variant);
}

.guide-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.stepper {
  display: flex;
  align-items: center;
  min-width: 0;
}

.st-group {
  flex: 1;
  width: 100%;
  min-width: 0;
  --m3e-button-container-height: 36px;
  --m3e-button-label-text-font-size: 13px;
  --m3e-button-label-text-line-height: 20px;
  --m3e-button-label-text-font-weight: 500;
  --m3e-button-leading-space: 8px;
  --m3e-button-trailing-space: 12px;
}

.st-no {
  width: 22px;
  height: 22px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 50%;
  background: var(--surface-container-highest);
  font-size: 11px;
  font-weight: 700;
  line-height: 1;
}

.st-no .material-symbols-rounded {
  font-size: 15px;
}

.st-no.done {
  background: var(--primary);
  color: var(--on-primary);
}

.step-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.lead {
  margin: 0;
  font-size: 13px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.row-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--well);
}

.row-card.missing {
  background: var(--surface-container-high);
}

.row-main {
  display: flex;
  align-items: flex-start;
  gap: 10px;
}

.glyph {
  width: 34px;
  height: 34px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--r-md);
  background: var(--surface-container);
  padding: 5px;
}

.row-text {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.row-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 8px;
  font-size: 14px;
  line-height: 22px;
}

.row-path {
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
  word-break: break-all;
}

.row-hint {
  margin: 0;
  font-size: 12px;
  line-height: 18px;
  color: var(--on-surface-variant);
  overflow-wrap: anywhere;
}

.row-hint.strong {
  color: var(--on-surface);
  font-size: 13px;
}

.row-warn {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: 6px 8px;
  border-radius: var(--r-sm);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 18px;
}

.row-warn .material-symbols-rounded {
  font-size: 16px;
  flex: none;
}

.row-actions {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 2px;
  flex: none;
}

.cmd-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 6px;
}

.login-cmd {
  max-width: 100%;
  box-sizing: border-box;
  padding: 2px 8px;
  border-radius: var(--r-sm);
  background: var(--surface-container-high);
  font-size: 12px;
  line-height: 20px;
  overflow-wrap: anywhere;
  word-break: break-all;
  user-select: text;
}

.edit-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px;
  border-radius: var(--r-md);
  background: var(--surface-container);
}

.edit-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.edit-row .grow {
  min-width: 0;
}

.edit-actions,
.mini-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 6px;
}


.diag-mini {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding: 8px 10px;
  border-radius: var(--r-md);
  font-size: 12px;
  line-height: 18px;
  overflow-wrap: anywhere;
  background: var(--tertiary-container);
  color: var(--on-tertiary-container);
}

.diag-mini b {
  font-size: 13px;
  font-weight: 600;
}

.diag-mini.diag-expired,
.diag-mini.diag-not_installed {
  background: var(--warn-container);
  color: var(--on-warn-container);
}

.diag-sug {
  font-weight: 500;
}

/* 运行中指示器：与原圆点同位置缩放到行内尺寸，不撑破状态胶囊 */
.chip-loader {
  --m3e-loading-indicator-container-size: 14px;
  --m3e-loading-indicator-active-indicator-size: 11.1px;
  width: 14px;
  height: 14px;
  flex: none;
  margin-right: 3px;
}

.quiet {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
  color: var(--on-surface-variant);
}

.spin {
  animation: guide-spin 0.9s linear infinite;
}

@keyframes guide-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (max-width: 640px) {
  .stepper {
    flex-wrap: wrap;
  }
  .st-line {
    display: none;
  }
}

.step-more {
  display: flex;
  justify-content: center;
  margin-top: 10px;
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>
