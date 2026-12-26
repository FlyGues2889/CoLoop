<script setup>
import { computed } from "vue";

const props = defineProps({
  mode: { type: String, default: "files" },
  files: { type: Array, default: () => [] },
  treeEntries: { type: Array, default: () => [] },
  treePath: { type: String, default: "" },
  treeTruncated: { type: Boolean, default: false },
  loading: { type: Boolean, default: false },
  treeLoading: { type: Boolean, default: false },
  selectedPath: { type: String, default: "" },
});

const emit = defineEmits(["select", "tree-entry", "mode"]);

const STATUS_META = {
  A: { icon: "add", cls: "st-add", label: "新增" },
  M: { icon: "edit", cls: "st-mod", label: "修改" },
  D: { icon: "delete", cls: "st-del", label: "删除" },
  R: { icon: "drive_file_move", cls: "st-mod", label: "重命名" },
  C: { icon: "copy_all", cls: "st-mod", label: "复制" },
  T: { icon: "texture", cls: "st-mod", label: "类型变化" },
  "?": { icon: "help", cls: "st-untracked", label: "未跟踪" },
};

function meta(status) {
  return STATUS_META[String(status || "M").charAt(0)] || STATUS_META.M;
}

const relParent = computed(() => {
  if (!props.treePath) return "";
  const i = props.treePath.lastIndexOf("/");
  return i >= 0 ? props.treePath.slice(0, i) : "";
});
</script>

<template>
  <aside class="review-files">
    <div class="files-head">
      <div class="mode-toggle" role="tablist" aria-label="左栏视图">
        <button
          class="mode-btn"
          :class="{ active: mode === 'files' }"
          @click="emit('mode', 'files')"
        >
          变更文件
        </button>
        <button
          class="mode-btn"
          :class="{ active: mode === 'tree' }"
          @click="emit('mode', 'tree')"
        >
          文件
        </button>
      </div>
    </div>

    <!-- 变更文件列表 -->
    <div v-if="mode === 'files'" class="files-list scroll-y">
      <div v-if="loading" class="files-empty tiny">读取差异中…</div>
      <div v-else-if="!files.length" class="files-empty tiny">暂无变更文件</div>
      <button
        v-for="f in files"
        :key="f.path"
        class="file-row"
        :class="{ active: f.path === selectedPath }"
        @click="emit('select', f.path)"
      >
        <span class="file-status" :class="meta(f.status).cls" :title="meta(f.status).label">
          <span class="material-symbols-rounded" aria-hidden="true">{{ meta(f.status).icon }}</span>
        </span>
        <span class="file-path mono" :title="f.path">{{ f.path }}</span>
        <span class="file-stat tiny">
          <span v-if="f.added" class="stat-add">+{{ f.added }}</span>
          <span v-if="f.deleted" class="stat-del">-{{ f.deleted }}</span>
        </span>
      </button>
    </div>

    <!-- 文件树 -->
    <div v-else class="tree-list scroll-y">
      <div v-if="treePath" class="tree-crumb" @click="emit('tree-entry', { kind: 'dir', name: relParent, up: true })">
        <span class="material-symbols-rounded" aria-hidden="true">arrow_back</span>
        <span class="mono">{{ relParent || "根目录" }}</span>
      </div>
      <div v-if="treeLoading" class="files-empty tiny">读取目录中…</div>
      <div v-else-if="!treeEntries.length" class="files-empty tiny">空目录</div>
      <button
        v-for="e in treeEntries"
        :key="e.name"
        class="file-row"
        :class="{ active: selectedPath && selectedPath.endsWith(e.name) }"
        @click="emit('tree-entry', e)"
      >
        <span class="file-status st-mod">
          <span class="material-symbols-rounded" aria-hidden="true">
            {{ e.kind === "dir" ? "folder" : "description" }}
          </span>
        </span>
        <span class="file-path mono" :title="e.name">{{ e.name }}</span>
        <span v-if="e.kind !== 'dir'" class="file-stat tiny mono">{{ e.size }}</span>
      </button>
      <div v-if="treeTruncated" class="files-empty tiny">条目过多，已截断显示</div>
    </div>
  </aside>
</template>

<style scoped>
.review-files {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  border-radius: var(--r-md);
  background: var(--surface-container-lowest);
  overflow: hidden;
}

.files-head {
  padding: 8px 10px;
  border-bottom: 1px solid var(--outline-variant);
}

.mode-toggle {
  display: inline-flex;
  gap: 4px;
  padding: 2px;
  border-radius: 999px;
  background: var(--surface-container-high);
}

.mode-btn {
  border: 0;
  background: transparent;
  padding: 4px 12px;
  border-radius: 999px;
  font-size: 12px;
  line-height: 16px;
  color: var(--on-surface-variant);
  cursor: pointer;
}

.mode-btn.active {
  background: var(--primary-container);
  color: var(--on-primary-container);
}

.files-list,
.tree-list {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  padding: 4px;
}

.tree-crumb {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  font-size: 12px;
  color: var(--on-surface-variant);
  cursor: pointer;
}

.tree-crumb .material-symbols-rounded {
  font-size: 16px;
}

.file-row {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  border: 0;
  background: transparent;
  padding: 6px 10px;
  border-radius: var(--r-sm);
  text-align: left;
  cursor: pointer;
  min-width: 0;
}

.file-row:hover {
  background: var(--surface-container-high);
}

.file-row.active {
  background: var(--primary-container);
}

.file-status {
  flex: none;
  display: inline-flex;
  width: 20px;
  justify-content: center;
  color: var(--on-surface-variant);
}

.file-status .material-symbols-rounded {
  font-size: 16px;
}

.st-add .material-symbols-rounded { color: var(--ok); }
.st-del .material-symbols-rounded { color: var(--error); }
.st-untracked .material-symbols-rounded { color: var(--on-surface-variant); }

.file-path {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  user-select: text;
}

.file-stat {
  flex: none;
  display: inline-flex;
  gap: 6px;
  font-size: 11px;
}

.stat-add { color: var(--ok); }
.stat-del { color: var(--error); }

.files-empty {
  padding: 16px 12px;
  color: var(--on-surface-variant);
}
</style>
