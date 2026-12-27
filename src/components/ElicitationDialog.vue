<script setup>
/* 结构化提问弹窗（ACP elicitation/create）
   - form：用 MarkdownView 渲染 message，按字段类型渲染文本 / 数字 / 单选 / 多选 / 开关，提交前校验
   - url：展示完整 URL，调用系统浏览器打开，等待后端 elicitation/complete 通知后由 App 移出队列关闭
   - 按钮：提交回答 / 无法回答/ 取消请求；ESC 等同取消请求 */
import { computed, nextTick, reactive, ref } from "vue";
import { openUrl } from "../lib/platform.js";
import { revealFormField } from "../lib/formReveal.js";
import AppDialog from "./AppDialog.vue";
import MarkdownView from "./MarkdownView.vue";
import {
  fieldOptions,
  initialModel,
  inputValueOf,
  kindLabel,
  modeLabel,
  validateField,
  validateModel,
} from "../lib/elicitation.js";

const props = defineProps({
  req: { type: Object, required: true },
});
const emit = defineEmits(["answer", "url-accept", "dismiss"]);

const isForm = computed(() => props.req.mode === "form" && !!props.req.form);
const isUrl = computed(() => props.req.mode === "url" && !!props.req.url);
const knownMode = computed(() => isForm.value || isUrl.value);
const form = computed(() => props.req.form || { fields: [] });
const fields = computed(() => form.value.fields || []);
const hasUnsupported = computed(() => fields.value.some((f) => f.kind === "unknown"));

/* 表单值（默认值由 initialModel 填好）；组件按 :key 重建，无需监听 req 变化 */
const model = reactive(initialModel(props.req.form));
const errors = reactive({});
const done = ref(false);
const urlOpened = ref(false);
const opening = ref(false);
const openError = ref("");
const bodyRef = ref(null);

const subText = computed(() => {
  const parts = [isUrl.value ? "打开链接" : isForm.value ? "填写表单" : modeLabel(props.req.mode)];
  if (props.req.scope?.toolCallId) parts.push(`工具调用 ${props.req.scope.toolCallId}`);
  if (props.req.scope?.requestId) parts.push(`请求 ${props.req.scope.requestId}`);
  const timeout = Number(props.req.timeoutSecs || 0);
  if (timeout > 0) parts.push(`${timeout} 秒后自动取消`);
  return parts.join(" · ");
});

const urlSpec = computed(() => (isUrl.value ? props.req.url : null));

function clearError(name) {
  if (errors[name]) delete errors[name];
}

function setValue(field, value) {
  model[field.name] = value;
  clearError(field.name);
}

function onTextInput(field, e) {
  setValue(field, inputValueOf(e));
}

function onSwitch(field, e) {
  setValue(field, !!e?.target?.checked);
}

function onSelect(field, e) {
  setValue(field, inputValueOf(e));
}

function toggleMulti(field, value, checked) {
  const cur = Array.isArray(model[field.name]) ? [...model[field.name]] : [];
  if (checked) {
    if (!cur.includes(value)) cur.push(value);
  } else {
    const i = cur.indexOf(value);
    if (i >= 0) cur.splice(i, 1);
  }
  setValue(field, cur);
}

function submit() {
  if (done.value || !isForm.value) return;
  for (const k of Object.keys(errors)) delete errors[k];
  const res = validateModel(form.value, model);
  if (!res.ok) {
    Object.assign(errors, res.errors);
    const first = fields.value.find((f) => res.errors[f.name])?.name || Object.keys(res.errors)[0];
    if (first) nextTick(() => revealFormField(bodyRef.value, first));
    return;
  }
  done.value = true;
  emit("answer", "accept", res.content);
}

function decline() {
  if (done.value) return;
  done.value = true;
  emit("answer", "decline", null);
}

function cancel() {
  if (done.value) return;
  done.value = true;
  if (urlOpened.value) {
    // URL 已打开且 accept 已投递：这里只关闭等待中的弹窗
    emit("dismiss");
    return;
  }
  emit("answer", "cancel", null);
}

/* m3e-dialog 的 ESC / 遮罩关闭统一视为取消请求 */
function onDialogClose() {
  cancel();
}

async function openExternal() {
  if (opening.value || !urlSpec.value) return;
  opening.value = true;
  openError.value = "";
  try {
    await openUrl(urlSpec.value.url);
    urlOpened.value = true;
    emit("url-accept");
  } catch (e) {
    openError.value = `打开浏览器失败：${e?.message || e || "未知错误"}`;
  } finally {
    opening.value = false;
  }
}

function blurField(field) {
  const err = validateField(field, model[field.name]);
  if (err) errors[field.name] = err;
  else clearError(field.name);
}
</script>

<template>
  <AppDialog open dismissible min-width="520px" max-width="680px" @close="onDialogClose">
    <template #header>
      <span class="dlg-title">需要你的回答</span>
      <span class="dlg-sub">{{ subText }}</span>
    </template>

    <div ref="bodyRef" class="elicit-body">
      <div class="elicit-msg">
        <MarkdownView :source="req.message" />
      </div>

      <!-- form 模式 -->
      <template v-if="isForm">
        <div v-if="form.title || form.description" class="form-meta">
          <div v-if="form.title" class="form-title">{{ form.title }}</div>
          <div v-if="form.description" class="form-desc">{{ form.description }}</div>
        </div>

        <div v-if="!fields.length" class="elicit-tip">此提问无需填写，可直接提交。</div>

        <div class="fields">
          <div v-for="f in fields" :key="f.name" class="field" :class="{ 'has-error': !!errors[f.name] }" :data-task-field="f.name">
            <div class="field-head">
              <span class="field-label">
                {{ f.title || f.name }}
                <span v-if="f.required" class="req" title="必填">*</span>
              </span>
              <span class="field-kind">{{ kindLabel(f.kind) }}</span>
            </div>
            <div v-if="f.description" class="field-desc">{{ f.description }}</div>

            <!-- 文本 -->
            <m3e-text-field
              v-if="f.kind === 'string'"
              variant="filled"
              autocomplete="off"
              spellcheck="false"
              :value="model[f.name]"
              :placeholder="f.format ? `格式：${f.format}` : f.max_length ? `最多 ${f.max_length} 字` : ''"
              @input="onTextInput(f, $event)"
              @blur="blurField(f)"
            ></m3e-text-field>

            <!-- 数字 / 整数 -->
            <m3e-text-field
              v-else-if="f.kind === 'number' || f.kind === 'integer'"
              variant="filled"
              autocomplete="off"
              inputmode="decimal"
              :value="model[f.name]"
              :placeholder="
                f.minimum != null || f.maximum != null
                  ? `${f.minimum != null ? f.minimum : '-∞'} ~ ${f.maximum != null ? f.maximum : '+∞'}`
                  : ''
              "
              @input="onTextInput(f, $event)"
              @blur="blurField(f)"
            ></m3e-text-field>

            <!-- 布尔开关 -->
            <label v-else-if="f.kind === 'boolean'" class="switch-line">
              <m3e-switch :checked="!!model[f.name]" @change="onSwitch(f, $event)"></m3e-switch>
              <span>{{ model[f.name] ? "是" : "否" }}</span>
            </label>

            <!-- 单选 -->
            <m3e-form-field v-else-if="f.kind === 'single_select'">
              <m3e-select
                :value="model[f.name] || ''"
                @change="onSelect(f, $event)"
              >
                <m3e-option value="" :selected="!model[f.name]">{{ f.required ? "请选择" : "请选择（可选）" }}</m3e-option>
                <m3e-option
                  v-for="o in fieldOptions(f)"
                  :key="o.value"
                  :value="o.value"
                  :selected="model[f.name] === o.value"
                >{{ o.label }}</m3e-option>
              </m3e-select>
            </m3e-form-field>

            <!-- 多选 -->
            <div v-else-if="f.kind === 'multi_select'" class="multi">
              <label v-for="o in fieldOptions(f)" :key="o.value" class="multi-item">
                <m3e-checkbox
                  :checked="Array.isArray(model[f.name]) && model[f.name].includes(o.value)"
                  @change="toggleMulti(f, o.value, $event?.target?.checked)"
                ></m3e-checkbox>
                <span class="multi-text">
                  <span class="multi-label">{{ o.label }}</span>
                  <span v-if="o.description" class="multi-desc">{{ o.description }}</span>
                </span>
              </label>
            </div>

            <!-- 未知字段类型：保留原始 schema，仅提示不可填写 -->
            <div v-else class="unknown-box">
              <span>暂不支持的字段类型，无法填写此字段。</span>
            </div>

            <div v-if="errors[f.name]" class="field-error">{{ errors[f.name] }}</div>
          </div>
        </div>

        </template>

      <!-- url 模式 -->
      <template v-else-if="isUrl">
        <div class="url-box">
          <div class="url-label">在浏览器中打开以下链接：</div>
          <div class="url-text mono">{{ urlSpec.url }}</div>
        </div>
        <div v-if="urlOpened" class="elicit-tip">
          等待网页确认后自动关闭。
        </div>
      </template>

      <!-- 未知模式：保留原始参数，只能拒绝或取消 -->
      <template v-else>
        <div class="elicit-warn">
          不支持此提问模式（{{ req.mode || "未知" }}），无法填写。
        </div>
        <pre v-if="req.raw" class="raw-box mono">{{ JSON.stringify(req.raw, null, 2) }}</pre>
      </template>
    </div>

    <template #actions>
      <div v-if="openError || hasUnsupported" class="dlg-foot-err">
        <p v-if="openError" class="inline-error" role="alert">
          <span class="material-symbols-rounded" aria-hidden="true">error</span>
          <span>{{ openError }}</span>
        </p>
        <p v-if="hasUnsupported" class="inline-error warn" role="status">
          <span class="material-symbols-rounded" aria-hidden="true">warning</span>
          <span>包含暂不支持的字段类型，无法提交。</span>
        </p>
      </div>
      <span class="grow"></span>
      <m3e-button variant="text" @click="cancel">
        <span class="material-symbols-rounded" slot="icon" aria-hidden="true">close</span>
        {{ urlOpened ? "关闭" : "取消请求" }}
      </m3e-button>
      <template v-if="isUrl">
        <m3e-button v-if="!urlOpened" variant="tonal" @click="decline">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">block</span>
          无法回答
        </m3e-button>
        <m3e-button v-if="!urlOpened" variant="filled" :disabled="opening" @click="openExternal">
          {{ opening ? "正在打开…" : "打开浏览器" }}
        </m3e-button>
        <m3e-button v-else variant="filled" disabled>
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">hourglass_top</span>
          等待网页完成…
        </m3e-button>
      </template>
      <template v-else>
        <m3e-button variant="tonal" @click="decline">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">block</span>
          无法回答
        </m3e-button>
        <m3e-button v-if="isForm" variant="filled" :disabled="hasUnsupported" @click="submit">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">check</span>
          提交回答
        </m3e-button>
      </template>
    </template>
  </AppDialog>
</template>

<style scoped>
.elicit-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 2px 0 4px;
}

.elicit-msg {
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
  color: var(--on-surface);
  font-size: 14px;
  line-height: 20px;
  overflow-wrap: anywhere;
  user-select: text;
}

.form-meta {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.form-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--on-surface);
}

.form-desc,
.field-desc {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.fields {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.field-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}

.field-label {
  font-size: 13px;
  font-weight: 600;
  color: var(--on-surface);
  overflow-wrap: anywhere;
}

.req {
  color: var(--error);
  margin-left: 2px;
}

.field-kind {
  flex: none;
  padding: 1px 8px;
  border-radius: var(--r-sm);
  background: var(--surface-container);
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 16px;
}

.switch-line {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--on-surface);
  cursor: pointer;
}

.multi {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
}

.multi-item {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  cursor: pointer;
}

.multi-text {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.multi-label {
  font-size: 13px;
  line-height: 18px;
  color: var(--on-surface);
}

.multi-desc {
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
}

.unknown-box {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 16px;
}

.unknown-box .material-symbols-rounded {
  font-size: 16px;
}

.field-error {
  font-size: 12px;
  line-height: 16px;
  color: var(--error);
  overflow-wrap: anywhere;
}

.url-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 12px 14px;
  border-radius: var(--r-lg);
  background: var(--surface-container-lowest);
}

.url-label {
  font-size: 12px;
  color: var(--on-surface-variant);
}

.url-text {
  font-size: 13px;
  line-height: 20px;
  color: var(--on-surface);
  word-break: break-all;
  user-select: text;
}

.elicit-tip {
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--surface-container);
  color: var(--on-surface-variant);
  font-size: 12px;
  line-height: 16px;
}

.elicit-warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--warn-container);
  color: var(--on-warn-container);
  font-size: 12px;
  line-height: 16px;
  overflow-wrap: anywhere;
}

.dlg-foot-err {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  max-width: min(360px, 100%);
}

.raw-box {
  max-height: 160px;
  margin: 0;
  padding: 10px 12px;
  overflow: auto;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 16px;
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}
</style>