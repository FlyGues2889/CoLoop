<script setup>
/* 浏览器远程访问配对页：无本地设备令牌时显示。
   输入 6 位配对码 + 设备名，POST /v1/pair 换取设备令牌并落 localStorage，
   成功后通知 App 层重新初始化服务桥。 */

import { ref } from "vue";
import { pairDevice, savedDeviceName } from "../lib/service.js";

const emit = defineEmits(["paired"]);

const code = ref("");
const deviceName = ref(savedDeviceName() || "");
const submitting = ref(false);
const error = ref("");

function sanitizeCode() {
  code.value = code.value.replace(/\D/g, "").slice(0, 6);
}

async function submit() {
  if (submitting.value) return;
  error.value = "";
  const codeValue = code.value.trim();
  const nameValue = deviceName.value.trim();
  if (!/^\d{6}$/.test(codeValue)) {
    error.value = "请输入 6 位数字配对码";
    return;
  }
  if (!nameValue) {
    error.value = "请填写设备名";
    return;
  }
  submitting.value = true;
  try {
    const state = await pairDevice(codeValue, nameValue);
    if (state.state === "connected") emit("paired");
    else error.value = state.lastError || "配对后仍未连接，请重试";
  } catch (e) {
    error.value = e?.message || "配对失败，请检查配对码后重试";
  } finally {
    submitting.value = false;
  }
}
</script>

<template>
  <div class="pair-gate">
    <div class="pair-card">
      <span class="material-symbols-rounded gate-icon" aria-hidden="true">link</span>
      <h1 class="gate-title">连接 CoLoop</h1>
      <p class="gate-sub">在本机 CoLoop 的「远程接入」中生成配对码，输入后即可在本设备访问。</p>

      <div class="field">
        <label class="field-label" for="pair-code">配对码</label>
        <input
          id="pair-code"
          v-model="code"
          class="code-input"
          type="text"
          inputmode="numeric"
          autocomplete="one-time-code"
          placeholder="6 位数字"
          maxlength="6"
          @input="sanitizeCode"
          @keyup.enter="submit"
        />
      </div>

      <div class="field">
        <label class="field-label" for="pair-device">设备名</label>
        <input
          id="pair-device"
          v-model="deviceName"
          class="name-input"
          type="text"
          placeholder="例如：我的手机"
          maxlength="40"
          @keyup.enter="submit"
        />
      </div>

      <p v-if="error" class="gate-error" role="alert">{{ error }}</p>

      <m3e-button
        variant="filled"
        class="pair-submit"
        :disabled="submitting"
        @click="submit"
      >
        {{ submitting ? "正在配对…" : "配对并进入" }}
      </m3e-button>
    </div>
  </div>
</template>

<style scoped>
.pair-gate {
  /* 位置由 App 传入的全局类 .below-titlebar 限定在标题栏以下，不在此写 inset:0 */
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
  background: var(--surface-container-low);
}

.pair-card {
  width: 100%;
  max-width: 380px;
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 28px 24px;
  border-radius: var(--r-xl);
  background: var(--surface);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.12);
}

.gate-icon {
  align-self: center;
  font-size: 28px;
  color: var(--primary);
}

.gate-title {
  margin: 0;
  font-size: 20px;
  line-height: 28px;
  font-weight: 700;
  text-align: center;
  color: var(--on-surface);
}

.gate-sub {
  margin: 0;
  font-size: 13px;
  line-height: 18px;
  text-align: center;
  color: var(--on-surface-variant);
}

.field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.field-label {
  font-size: 12px;
  line-height: 16px;
  font-weight: 500;
  letter-spacing: 0.03em;
  color: var(--on-surface-variant);
}

.code-input,
.name-input {
  width: 100%;
  min-width: 0;
  padding: 12px 14px;
  border: none;
  border-radius: var(--r-md);
  outline: none;
  background: var(--surface-container-low);
  color: var(--on-surface);
  font-family: inherit;
  font-size: 16px;
  line-height: 24px;
  caret-color: var(--primary);
}

.code-input {
  font-family: "Maple Mono NF CN", ui-monospace, monospace;
  font-size: 24px;
  letter-spacing: 0.5em;
  text-align: center;
}

.code-input:focus-visible,
.name-input:focus-visible {
  box-shadow: inset 0 0 0 2px var(--primary);
}

.gate-error {
  margin: 0;
  font-size: 13px;
  line-height: 18px;
  color: var(--error);
  text-align: center;
}

.pair-submit {
  width: 100%;
}
</style>
