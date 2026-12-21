<script setup>
import { computed } from "vue";

const props = defineProps({
  diff: { type: String, default: "" },
  file: { type: String, default: "" },
  loading: { type: Boolean, default: false },
  emptyText: { type: String, default: "没有可显示的 diff" },
});

const rows = computed(() => {
  const text = String(props.diff || "");
  if (!text.trim()) return [];
  const out = [];
  let oldNo = 0;
  let newNo = 0;
  for (const raw of text.split(/\r?\n/)) {
    if (raw.startsWith("@@")) {
      const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)$/.exec(raw);
      if (m) {
        oldNo = Number(m[1]);
        newNo = Number(m[2]);
        out.push({ type: "hunk", text: raw });
        continue;
      }
    }
    if (/^(diff --git |index |--- |\+\+\+ |new file mode|deleted file mode|similarity index|rename from|rename to|old mode|new mode|Binary files )/.test(raw)) {
      out.push({ type: "meta", text: raw });
      continue;
    }
    if (raw.startsWith("+")) {
      out.push({ type: "add", oldNo: "", newNo: newNo++, text: raw.slice(1) });
    } else if (raw.startsWith("-")) {
      out.push({ type: "del", oldNo: oldNo++, newNo: "", text: raw.slice(1) });
    } else if (raw.startsWith("\\")) {
      out.push({ type: "note", oldNo: "", newNo: "", text: raw });
    } else if (raw.startsWith(" ")) {
      out.push({ type: "ctx", oldNo: oldNo++, newNo: newNo++, text: raw.slice(1) });
    } else if (raw === "") {
      // 首尾空行不显示
    } else {
      out.push({ type: "ctx", oldNo: oldNo ? oldNo++ : "", newNo: newNo ? newNo++ : "", text: raw });
    }
  }
  return out;
});
</script>

<template>
  <div class="diff-view" :aria-label="file ? `${file} 的差异` : '差异内容'">
    <div v-if="file" class="diff-file">
      <span class="material-symbols-rounded" aria-hidden="true">description</span>
      <span class="mono diff-path">{{ file }}</span>
    </div>
    <div v-if="loading" class="diff-loading">
      <span class="material-symbols-rounded spin" aria-hidden="true">progress_activity</span>
      <span class="tiny">读取差异中…</span>
    </div>
    <div v-else-if="!rows.length" class="diff-empty tiny">{{ emptyText }}</div>
    <div v-else class="diff-body scroll-y">
      <div
        v-for="(r, i) in rows"
        :key="i"
        class="diff-row"
        :class="`diff-${r.type}`"
      >
        <template v-if="r.type === 'add' || r.type === 'del' || r.type === 'ctx'">
          <span class="diff-ln">{{ r.oldNo }}</span>
          <span class="diff-ln">{{ r.newNo }}</span>
          <span class="diff-sign" aria-hidden="true">{{ r.type === "add" ? "+" : r.type === "del" ? "-" : " " }}</span>
          <span class="diff-text mono">{{ r.text }}</span>
        </template>
        <span v-else class="diff-raw mono">{{ r.text }}</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.diff-view {
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  overflow: hidden;
}

.diff-file {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 12px;
  background: var(--surface-container-low);
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  min-width: 0;
}

.diff-file .material-symbols-rounded {
  font-size: 16px;
}

.diff-path {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.diff-loading,
.diff-empty {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 16px 12px;
  color: var(--on-surface-variant);
}

.diff-body {
  overflow: auto;
  max-height: 100%;
  font-size: 12px;
  line-height: 18px;
  padding: 4px 0;
}

.diff-row {
  display: flex;
  align-items: flex-start;
  min-width: max-content;
  white-space: pre;
}

.diff-ln {
  flex: none;
  width: 36px;
  padding: 0 6px 0 0;
  text-align: right;
  color: var(--on-surface-variant);
  opacity: 0.7;
  user-select: none;
  font-family: var(--mono, ui-monospace, monospace);
}

.diff-sign {
  flex: none;
  width: 18px;
  text-align: center;
  user-select: none;
  font-weight: 600;
}

.diff-text {
  padding-right: 14px;
  user-select: text;
}

.diff-add {
  background: color-mix(in srgb, var(--ok-container) 58%, transparent);
  color: var(--on-surface);
}

.diff-add .diff-sign {
  color: var(--ok);
}

.diff-del {
  background: color-mix(in srgb, var(--error-container) 62%, transparent);
  color: var(--on-surface);
}

.diff-del .diff-sign {
  color: var(--error);
}

.diff-hunk {
  margin-top: 4px;
  padding: 3px 12px;
  background: var(--surface-container);
  color: var(--primary);
  font-size: 12px;
  line-height: 18px;
  font-family: var(--mono, ui-monospace, monospace);
}

.diff-meta {
  padding: 1px 12px;
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 16px;
  font-family: var(--mono, ui-monospace, monospace);
}

.diff-note {
  padding: 1px 12px;
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 16px;
}

.spin {
  animation: diff-spin 0.9s linear infinite;
}

@keyframes diff-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>