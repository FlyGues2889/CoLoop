<script setup>
import DiffViewer from "../DiffViewer.vue";
import { shortHash } from "../../gitGraph.js";
import { fullTime } from "../../composables/useClock.js";

const props = defineProps({
  selectedHash: { type: String, default: "" },
  detail: { type: Object, default: null },
  detailLoading: { type: Boolean, default: false },
  canWrite: { type: Boolean, default: false },
  fallbackNote: { type: String, default: "" },
  knownHashes: { type: Set, default: () => new Set() },
});

const emit = defineEmits(["copy", "action", "select", "pick-file"]);

function isKnown(hash) {
  return props.knownHashes.has(hash);
}

function statusKey(status) {
  const s = String(status || "").toUpperCase();
  if (s.startsWith("A") || s === "?") return "add";
  if (s.startsWith("D")) return "del";
  if (s.startsWith("R") || s.startsWith("C")) return "ren";
  if (s.startsWith("U")) return "untracked";
  return "mod";
}

function statusLetter(status) {
  const s = String(status || "").toUpperCase();
  if (!s) return "·";
  if (s === "??" || s === "?") return "U";
  return s.slice(0, 1);
}

function shortRefName(hash) {
  return shortHash(hash);
}

function emptyDiffText() {
  const d = props.detail;
  if (!d) return "没有可显示的差异";
  if (!d.extended) return "基础模式不显示文件 diff";
  if (!d.file) return "选择一个文件查看 diff";
  return "该文件没有可显示的差异";
}

function pickFile(f) {
  emit("pick-file", f.path);
}
</script>

<template>
  <template v-if="!selectedHash">
    <div class="cg-center cg-detail-hint">
      <span class="material-symbols-rounded cg-empty-ic" aria-hidden="true">touch_app</span>
      <span class="tiny">选择提交查看详情</span>
    </div>
  </template>
  <template v-else-if="detailLoading">
    <div class="cg-center">
      <span class="material-symbols-rounded spin cg-big-spin" aria-hidden="true">progress_activity</span>
      <span class="tiny">读取提交详情…</span>
    </div>
  </template>
  <template v-else-if="detail">
    <div v-if="detail.error" class="cg-detail-inner">
      <m3e-callout variant="error">
        <span slot="label">读取提交详情失败</span>
        {{ detail.error }}
      </m3e-callout>
    </div>
    <div v-else class="cg-detail-inner">
      <div class="cg-detail-head">
        <div class="cg-detail-title">
          <span class="cg-hash-chip mono" :title="detail.hash">{{ shortHash(detail.hash) }}</span>
          <h4>{{ detail.subject || "（无提交说明）" }}</h4>
        </div>
        <m3e-icon-button
          variant="text"
          size="small"
          aria-label="复制提交哈希"
          title="复制完整哈希"
          @click="emit('copy', detail.hash, '提交哈希')"
        >
          <span class="material-symbols-rounded" aria-hidden="true">content_copy</span>
        </m3e-icon-button>
        <m3e-icon-button
          v-if="canWrite"
          variant="text"
          size="small"
          aria-label="在此提交新建标签"
          title="在此提交新建标签"
          @click="emit('action', 'tag', detail.hash)"
        >
          <span class="material-symbols-rounded" aria-hidden="true">new_label</span>
        </m3e-icon-button>
      </div>

      <pre v-if="detail.message && detail.message !== detail.subject" class="cg-message">{{ detail.message }}</pre>

      <div class="cg-meta-grid">
        <div>
          <span class="cg-mk">作者</span>
          <span class="cg-mv">{{ detail.author || "未知作者" }}</span>
        </div>
        <div>
          <span class="cg-mk">时间</span>
          <span class="cg-mv" :title="fullTime(detail.time)">{{ detail.time ? fullTime(detail.time) : "—" }}</span>
        </div>
        <div v-if="detail.parents && detail.parents.length">
          <span class="cg-mk">父提交</span>
          <span class="cg-mv cg-parents">
            <m3e-button
              v-for="p in detail.parents"
              :key="p"
              variant="text"
              size="extra-small"
              class="cg-parent mono"
              :class="{ clickable: isKnown(p) }"
              :title="p"
              :disabled="!isKnown(p)"
              @click="emit('select', p)"
            >{{ shortRefName(p) }}</m3e-button>
          </span>
        </div>
      </div>

      <div v-if="!detail.extended" class="cg-fallback-note">
        <m3e-callout variant="secondary">
          <span slot="label">基础模式</span>
          {{ fallbackNote || "当前版本仅显示提交的基础信息与文件列表。" }}
        </m3e-callout>
      </div>

      <div class="cg-files-head">
        <span class="material-symbols-rounded" aria-hidden="true">folder_open</span>
        <b>文件变更</b>
        <span class="tiny cg-files-count">{{ detail.files?.length || 0 }}</span>
        <span class="grow"></span>
        <span v-if="detail.stats" class="cg-stats mono">
          <span class="add">+{{ detail.stats.additions }}</span>
          <span class="del">-{{ detail.stats.deletions }}</span>
        </span>
      </div>

      <m3e-list v-if="detail.files && detail.files.length" variant="segmented" class="cg-files">
        <m3e-list-item
          v-for="f in detail.files"
          :key="f.path"
          class="cg-file-row nav-item"
          :selected="detail.file === f.path"
          :title="f.path"
          @click="pickFile(f)"
        >
          <span slot="leading" class="material-symbols-rounded" aria-hidden="true">description</span>
          <span class="cg-file-line">
            <span class="cg-status mono" :class="'st-' + statusKey(f.status)">{{ statusLetter(f.status) }}</span>
            <span class="mono cg-file-path">{{ f.path }}</span>
            <span v-if="f.sector" class="cg-sector">{{ f.sector }}</span>
            <span v-if="f.additions != null || f.deletions != null" class="cg-file-stat mono">
              <span v-if="f.additions != null" class="add">+{{ f.additions }}</span>
              <span v-if="f.deletions != null" class="del">-{{ f.deletions }}</span>
            </span>
          </span>
        </m3e-list-item>
      </m3e-list>
      <p v-else class="cg-quiet tiny">
        {{ detail.noFilesNote || (detail.extended ? "该提交没有文件变更" : "暂无文件列表") }}
      </p>

      <div v-if="detail.file || (detail.extended && detail.files && detail.files.length)" class="cg-diff-box">
        <DiffViewer
          v-if="detail.file"
          :diff="detail.diff"
          :file="detail.file"
          :loading="!!detail.fileLoading"
          :empty-text="emptyDiffText()"
        />
        <p class="cg-quiet tiny">选择文件查看 diff</p>
      </div>

      <div v-if="canWrite" class="cg-actions">
        <m3e-button variant="tonal" size="extra-small" @click="emit('action', 'cherry-pick', detail.hash)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">content_paste_go</span>
          Cherry-pick
        </m3e-button>
        <m3e-button variant="outlined" size="extra-small" @click="emit('action', 'revert', detail.hash)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">undo</span>
          Revert
        </m3e-button>
        <m3e-button variant="outlined" size="extra-small" @click="emit('action', 'reset', detail.hash)">
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">restart_alt</span>
          Reset…
        </m3e-button>
      </div>
    </div>
  </template>
</template>

<style scoped src="./BranchCommitDetail.css"></style>
