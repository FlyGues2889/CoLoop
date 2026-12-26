<script setup>
import { computed } from "vue";
import DiffViewer from "./DiffViewer.vue";

const props = defineProps({
  branch: { type: Object, default: null },
  refInfo: { type: Object, default: null },
  state: { type: Object, default: () => ({ changes: [], dirty_total: 0, stashes: [] }) },
  extended: { type: Boolean, default: false },
  loading: { type: Boolean, default: false },
  busy: { type: Object, default: () => ({}) },
  commitMessage: { type: String, default: "" },
  stashNote: { type: String, default: "" },
  branchFiles: { type: Array, default: () => [] },
  selectedChange: { type: Object, default: null },
  mainBranch: { type: String, default: "main" },
});

const emit = defineEmits([
  "commit-message",
  "stash-note",
  "stage",
  "unstage",
  "discard",
  "stage-all",
  "unstage-all",
  "commit",
  "refresh",
  "file-click",
  "close-diff",
  "stash-push",
  "stash-pop",
  "stash-drop",
]);

const isCurrent = computed(() => !!props.branch?.current);
const changes = computed(() => props.state?.changes || []);
const stashes = computed(() => props.state?.stashes || []);

function isUntracked(c) {
  const s = String(c?.status || "").toUpperCase();
  return !!(c?.untracked || s === "U" || s === "??" || s === "?");
}

const staged = computed(() => changes.value.filter((c) => c.staged === true));
const untracked = computed(() => changes.value.filter((c) => c.staged === false && isUntracked(c)));
const unstaged = computed(() => changes.value.filter((c) => c.staged === false && !isUntracked(c)));
const grouped = computed(() => props.extended && changes.value.some((c) => c.staged !== null));

const sections = computed(() => {
  if (!isCurrent.value) return [];
  if (grouped.value) {
    return [
      { id: "staged", label: "暂存的更改", kind: "staged", icon: "inventory_2", items: staged.value },
      { id: "unstaged", label: "更改", kind: "unstaged", icon: "edit_note", items: unstaged.value },
      { id: "untracked", label: "未跟踪", kind: "untracked", icon: "fiber_new", items: untracked.value },
    ].filter((s) => s.items.length);
  }
  if (!changes.value.length) return [];
  return [{ id: "all", label: "未提交的更改", kind: "flat", icon: "description", items: changes.value }];
});

const dirtyCount = computed(() => props.state?.dirty_total ?? changes.value.length);
const stagedCount = computed(() => staged.value.length);
const canCommit = computed(
  () => props.extended && isCurrent.value && !!props.commitMessage.trim() && stagedCount.value > 0 && !props.busy?.commit
);

const branchFilesList = computed(() => {
  const raw = props.refInfo?.files?.length ? props.refInfo.files : props.branchFiles || [];
  return raw
    .map((f) => (typeof f === "string" ? { path: f, status: "", sector: "" } : f))
    .filter((f) => f && f.path);
});

const baseLabel = computed(() => props.refInfo?.aheadBase || props.mainBranch || "main");
const diffTitle = computed(() => props.selectedChange?.path || "");

function statusKey(status) {
  const s = String(status || "").toUpperCase();
  if (s === "??" || s === "U" || s === "?") return "untracked";
  if (s.startsWith("A")) return "add";
  if (s.startsWith("D")) return "del";
  if (s.startsWith("R") || s.startsWith("C")) return "ren";
  return "mod";
}

function statusLetter(status, untrackedFlag = false) {
  const s = String(status || "").toUpperCase();
  if (untrackedFlag || s === "??" || s === "?") return "U";
  if (!s || s === "U") return "M";
  return s.slice(0, 1);
}

function changeKey(c) {
  return `${c.staged ? 1 : 0}|${c.path}`;
}

function isPathBusy(c) {
  return !!props.busy?.paths?.[changeKey(c)];
}

function isSelected(c) {
  const sel = props.selectedChange;
  return !!sel && sel.path === c.path && !!sel.staged === !!c.staged;
}

function tryCommit() {
  if (canCommit.value) emit("commit");
}

function onMessageInput(e) {
  emit("commit-message", e?.target?.value ?? "");
}

function onStashInput(e) {
  emit("stash-note", e?.target?.value ?? "");
}

function rowClick(c) {
  if (!props.extended) return;
  emit("file-click", c);
}

function isStashBusy(s) {
  return !!props.busy?.stashes?.[s.ref];
}
</script>

<template>
  <div class="ch-wrap">
    <!-- 当前分支：工作区更改 + 提交 + Stash -->
    <template v-if="isCurrent">
      <div class="ch-head">
        <div class="ch-title">
          <span class="material-symbols-rounded" aria-hidden="true">difference</span>
          <b>工作区更改</b>
          <span class="ch-count" :class="{ clean: !dirtyCount }">
            {{ dirtyCount ? `${dirtyCount} 个文件` : "干净" }}
          </span>
        </div>
        <span class="grow"></span>
        <m3e-button
          v-if="extended && stagedCount"
          variant="text"
          size="extra-small"
          :disabled="!!busy.unstageAll || !!busy.commit"
          @click="$emit('unstage-all')"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">remove_done</span>
          取消全部暂存
        </m3e-button>
        <m3e-button
          v-if="extended && unstaged.length + untracked.length"
          variant="text"
          size="extra-small"
          :disabled="!!busy.stageAll || !!busy.commit"
          @click="$emit('stage-all')"
        >
          <span class="material-symbols-rounded" slot="icon" aria-hidden="true">done_all</span>
          暂存全部
        </m3e-button>
        <m3e-icon-button
          variant="text"
          size="small"
          aria-label="刷新更改"
          title="刷新更改"
          :disabled="loading"
          @click="$emit('refresh')"
        >
          <span class="material-symbols-rounded" :class="{ spin: loading }" aria-hidden="true">refresh</span>
        </m3e-icon-button>
      </div>

      <m3e-callout v-if="!extended" variant="secondary" class="ch-note">
        <span slot="label">基础模式</span>
        仅显示未提交文件，暂存与提交不可用。
      </m3e-callout>

      <!-- 提交区 -->
      <div class="ch-composer">
        <label class="flabel" for="branch-commit-msg">提交信息</label>
        <textarea
          id="branch-commit-msg"
          class="form-ta ch-msg"
          aria-label="提交信息"
          rows="2"
          autocomplete="off"
          spellcheck="false"
          :value="commitMessage"
          :disabled="!extended || !!busy.commit"
          @input="onMessageInput"
          @keydown.ctrl.enter.prevent="tryCommit"
          @keydown.meta.enter.prevent="tryCommit"
        ></textarea>
        <div class="ch-composer-foot">
          <span class="tiny ch-composer-hint">
            <template v-if="!extended">暂不支持提交</template>
            <template v-else-if="busy.commit">
              <span class="material-symbols-rounded spin ic-inline" aria-hidden="true">progress_activity</span>正在提交…
            </template>
            <template v-else-if="stagedCount">已暂存 {{ stagedCount }} 个文件，可提交</template>
            <template v-else>暂存更改后可提交</template>
          </span>
          <m3e-button variant="filled" size="small" :disabled="!canCommit" @click="tryCommit">
            <span class="material-symbols-rounded" slot="icon" aria-hidden="true">check</span>
            提交{{ stagedCount ? ` (${stagedCount})` : "" }}
          </m3e-button>
        </div>
      </div>

      <!-- 更改列表 -->
      <div v-if="loading && !changes.length" class="ch-center">
        <span class="material-symbols-rounded spin ch-big-spin" aria-hidden="true">progress_activity</span>
        <span class="tiny">读取工作区状态…</span>
      </div>
      <div v-else-if="!changes.length" class="ch-center ch-clean">
        <span class="material-symbols-rounded ch-clean-ic" aria-hidden="true">check_circle</span>
        <span class="tiny">工作区干净</span>
      </div>
      <template v-else>
        <m3e-list
          v-for="sec in sections"
          :key="sec.id"
          variant="segmented"
          class="ch-list"
          :aria-label="sec.label"
        >
          <m3e-list-item class="ch-group">
            <span slot="leading" class="material-symbols-rounded ch-group-ic" aria-hidden="true">{{ sec.icon }}</span>
            <span class="ch-group-name">{{ sec.label }}</span>
            <span slot="trailing" class="ch-group-trail">
              <span class="ch-sec-count">{{ sec.items.length }}</span>
              <m3e-icon-button
                v-if="extended && sec.id === 'staged'"
                variant="text"
                size="extra-small"
                width="narrow"
                aria-label="取消全部暂存"
                title="全部取消暂存"
                :disabled="!!busy.unstageAll || !!busy.commit"
                @click.stop="$emit('unstage-all')"
              >
                <span class="material-symbols-rounded" aria-hidden="true">remove_done</span>
              </m3e-icon-button>
              <m3e-icon-button
                v-if="extended && sec.id !== 'staged'"
                variant="text"
                size="extra-small"
                width="narrow"
                aria-label="暂存此组全部文件"
                title="全部暂存"
                :disabled="!!busy.stageAll || !!busy.commit"
                @click.stop="$emit('stage-all', sec.items)"
              >
                <span class="material-symbols-rounded" aria-hidden="true">done_all</span>
              </m3e-icon-button>
            </span>
          </m3e-list-item>

          <m3e-list-item
            v-for="c in sec.items"
            :key="changeKey(c)"
            class="ch-item nav-item"
            :class="{ clickable: extended, selected: isSelected(c), 'is-busy': isPathBusy(c) }"
            :selected="isSelected(c) ? '' : undefined"
            :title="c.path"
            :role="extended ? 'button' : undefined"
            :tabindex="extended ? 0 : undefined"
            :aria-pressed="extended ? isSelected(c) : undefined"
            :aria-busy="isPathBusy(c) ? 'true' : undefined"
            @click="rowClick(c)"
            @keydown.enter.prevent="rowClick(c)"
            @keydown.space.prevent="rowClick(c)"
          >
            <span class="mono ch-path">{{ c.path }}</span>
            <span slot="supporting-text" class="ch-meta">
              <span class="ch-status mono" :class="'st-' + statusKey(c.status)">{{ statusLetter(c.status, c.untracked) }}</span>
              <span v-if="c.sector" class="ch-sector" :title="c.sector">{{ c.sector }}</span>
              <span v-if="extended && (c.additions != null || c.deletions != null)" class="ch-stat mono">
                <span v-if="c.additions != null" class="add">+{{ c.additions }}</span>
                <span v-if="c.deletions != null" class="del">-{{ c.deletions }}</span>
              </span>
            </span>
            <span v-if="extended" slot="trailing" class="ch-actions" @keydown.stop>
              <template v-if="sec.id === 'staged' || c.staged === true">
                <m3e-icon-button
                  variant="text"
                  size="extra-small"
                  width="narrow"
                  aria-label="取消暂存"
                  title="取消暂存"
                  :disabled="isPathBusy(c) || !!busy.commit"
                  @click.stop="$emit('unstage', [c.path])"
                >
                  <span class="material-symbols-rounded" aria-hidden="true">remove</span>
                </m3e-icon-button>
              </template>
              <template v-else>
                <m3e-icon-button
                  variant="text"
                  size="extra-small"
                  width="narrow"
                  aria-label="暂存更改"
                  title="暂存更改"
                  :disabled="isPathBusy(c) || !!busy.commit"
                  @click.stop="$emit('stage', [c.path])"
                >
                  <span class="material-symbols-rounded" aria-hidden="true">add</span>
                </m3e-icon-button>
                <m3e-icon-button
                  variant="text"
                  size="extra-small"
                  width="narrow"
                  aria-label="丢弃更改"
                  title="丢弃更改"
                  :disabled="isPathBusy(c) || !!busy.commit"
                  @click.stop="$emit('discard', [c])"
                >
                  <span class="material-symbols-rounded" aria-hidden="true">undo</span>
                </m3e-icon-button>
              </template>
            </span>
          </m3e-list-item>
        </m3e-list>
        <p v-if="state.dirty_capped" class="tiny ch-capped">
          仅列出前 {{ changes.length }} 个未提交文件，共 {{ state.dirty_total }} 个
        </p>
      </template>

      <!-- 工作区单文件 diff -->
      <div v-if="selectedChange" class="ch-diff">
        <div class="ch-diff-head">
          <span class="material-symbols-rounded" aria-hidden="true">difference</span>
          <b class="mono ch-diff-title">{{ diffTitle }}</b>
          <span class="grow"></span>
          <m3e-icon-button variant="text" size="extra-small" aria-label="关闭 diff" title="关闭" @click="$emit('close-diff')">
            <span class="material-symbols-rounded" aria-hidden="true">close</span>
          </m3e-icon-button>
        </div>
        <m3e-callout v-if="selectedChange.error" variant="error">
          <span slot="label">读取文件差异失败</span>
          {{ selectedChange.error }}
        </m3e-callout>
        <DiffViewer
          v-else
          :diff="selectedChange.diff"
          :file="selectedChange.path"
          :loading="!!selectedChange.loading"
          :empty-text="selectedChange.staged ? '暂存区没有可显示的差异' : '没有可显示的差异'"
        />
      </div>

      <!-- Stash -->
      <div class="ch-stash">
        <m3e-list variant="segmented" class="ch-list" aria-label="Stash">
          <m3e-list-item class="ch-group ch-stash-head">
            <span slot="leading" class="material-symbols-rounded ch-group-ic" aria-hidden="true">inventory</span>
            <span class="ch-group-name">Stash</span>
            <span slot="trailing" class="ch-sec-count">{{ stashes.length }}</span>
            <div slot="supporting-text" class="ch-stash-form">
              <m3e-text-field
                class="ch-stash-field"
                label="Stash 说明（可选）"
                variant="filled"
                :value="stashNote"
                :disabled="!extended || !!busy.stashPush"
                placeholder="例如：切换分支前暂存"
                @input="onStashInput"
              ></m3e-text-field>
              <m3e-button
                variant="tonal"
                size="small"
                :disabled="!extended || !dirtyCount || !!busy.stashPush"
                :title="!extended ? '暂不支持 Stash' : !dirtyCount ? '没有可暂存的更改' : '暂存当前未提交改动'"
                @click="$emit('stash-push')"
              >
                <span class="material-symbols-rounded" slot="icon" :class="{ spin: busy.stashPush }" aria-hidden="true">{{
                  busy.stashPush ? "progress_activity" : "archive"
                }}</span>
                暂存工作区
              </m3e-button>
            </div>
          </m3e-list-item>
          <m3e-list-item
            v-for="s in stashes"
            :key="s.ref"
            class="ch-stash-item"
            :class="{ 'is-busy': isStashBusy(s) }"
          >
            <span slot="leading" class="material-symbols-rounded ch-stash-ic" aria-hidden="true">inventory_2</span>
            <span class="mono ch-stash-ref" :title="s.ref">{{ s.ref }}</span>
            <span slot="supporting-text" class="ch-stash-msg" :title="s.message || '（无说明）'">{{ s.message || "（无说明）" }}</span>
            <span slot="trailing" class="ch-actions" @keydown.stop>
              <m3e-icon-button
                variant="text"
                size="extra-small"
                width="narrow"
                aria-label="恢复并移除该 Stash"
                title="Pop（恢复并移除）"
                :disabled="!extended || isStashBusy(s)"
                @click.stop="$emit('stash-pop', s)"
              >
                <span class="material-symbols-rounded" aria-hidden="true">unarchive</span>
              </m3e-icon-button>
              <m3e-icon-button
                variant="text"
                size="extra-small"
                width="narrow"
                aria-label="删除该 Stash"
                title="Drop（删除）"
                :disabled="!extended || isStashBusy(s)"
                @click.stop="$emit('stash-drop', s)"
              >
                <span class="material-symbols-rounded" aria-hidden="true">delete</span>
              </m3e-icon-button>
            </span>
          </m3e-list-item>
        </m3e-list>
        <p v-if="!stashes.length" class="tiny ch-quiet">暂无 Stash</p>
      </div>
    </template>

    <!-- 非当前分支：相对主分支的改动文件 -->
    <template v-else>
      <div class="ch-head">
        <div class="ch-title">
          <span class="material-symbols-rounded" aria-hidden="true">difference</span>
          <b>相对 {{ baseLabel }} 的改动</b>
          <span class="ch-count" :class="{ clean: !branchFilesList.length }">
            {{ branchFilesList.length ? `${branchFilesList.length} 个文件` : "无改动" }}
          </span>
        </div>
        <span class="grow"></span>
        <m3e-icon-button
          variant="text"
          size="small"
          aria-label="刷新"
          title="刷新项目扫描"
          :disabled="loading"
          @click="$emit('refresh')"
        >
          <span class="material-symbols-rounded" :class="{ spin: loading }" aria-hidden="true">refresh</span>
        </m3e-icon-button>
      </div>
      <m3e-callout variant="secondary" class="ch-note">
        <span slot="label">非当前分支</span>
        该分支相对 {{ baseLabel }} 的改动文件；切换到该分支后可暂存并提交。
      </m3e-callout>
      <div v-if="loading && !branchFilesList.length" class="ch-center">
        <span class="material-symbols-rounded spin ch-big-spin" aria-hidden="true">progress_activity</span>
        <span class="tiny">读取分支改动…</span>
      </div>
      <div v-else-if="!branchFilesList.length" class="ch-center ch-clean">
        <span class="material-symbols-rounded ch-clean-ic" aria-hidden="true">check_circle</span>
        <span class="tiny">没有相对 {{ baseLabel }} 的改动文件</span>
      </div>
      <m3e-list v-else variant="segmented" class="ch-list ch-branch-files" aria-label="改动文件">
        <m3e-list-item v-for="f in branchFilesList" :key="f.path" class="ch-item" :title="f.path">
          <span class="mono ch-path">{{ f.path }}</span>
          <span slot="supporting-text" class="ch-meta">
            <span class="ch-status mono" :class="'st-' + statusKey(f.status)">{{ statusLetter(f.status) }}</span>
            <span v-if="f.sector" class="ch-sector" :title="f.sector">{{ f.sector }}</span>
          </span>
        </m3e-list-item>
      </m3e-list>
    </template>
  </div>
</template>

<style scoped>
.ch-wrap {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.ch-head {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  min-width: 0;
}

.ch-title {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 14px;
  line-height: 20px;
}

.ch-title > .material-symbols-rounded {
  font-size: 19px;
  color: var(--on-surface-variant);
}

.ch-count {
  padding: 1px 8px;
  border-radius: var(--r-full);
  background: var(--secondary-container);
  color: var(--on-secondary-container);
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
}

.ch-count.clean {
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  font-weight: 500;
}

.ch-note {
  --m3e-callout-label-font-size: 12px;
}

.ch-composer {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border-radius: var(--r-md);
  background: var(--well);
  min-width: 0;
}

.ch-msg {
  width: 100%;
  min-width: 0;
}

.ch-composer-foot {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  min-width: 0;
}

.ch-composer-hint {
  flex: 1;
  color: var(--on-surface-variant);
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}

.ic-inline {
  font-size: 14px;
}

.ch-center {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 26px 16px;
  border-radius: var(--r-md);
  background: var(--well);
  color: var(--on-surface-variant);
  text-align: center;
}

.ch-clean-ic {
  font-size: 30px;
  color: var(--ok);
}

.ch-big-spin {
  font-size: 28px;
  color: var(--primary);
}

.ch-list {
  flex: none;
  overflow: visible;
  min-width: 0;
  --m3e-list-item-font-size: 13px;
  --m3e-list-item-line-height: 18px;
  --m3e-list-item-font-weight: 400;
  --m3e-list-item-tracking: normal;
  --m3e-list-item-supporting-text-font-size: 12px;
  --m3e-list-item-supporting-text-line-height: 16px;
  --m3e-list-item-one-line-height: 40px;
  --m3e-list-item-two-line-height: 56px;
}

.ch-group {
  --m3e-list-item-one-line-height: 40px;
}

.ch-group-ic {
  font-size: 20px;
}

.ch-group-name {
  display: block;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  line-height: 16px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--on-surface-variant);
}

.ch-group-trail {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: none;
}

.ch-sec-count {
  min-width: 18px;
  padding: 0 5px;
  border-radius: var(--r-full);
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 15px;
  text-align: center;
  font-weight: 600;
}

.ch-item {
  min-width: 0;
}

.ch-item.clickable {
  cursor: pointer;
}

.ch-item.clickable:not(.selected):hover {
  --m3e-list-item-container-color: color-mix(in srgb, var(--on-surface) 8%, transparent);
}

.ch-item.selected {
  --m3e-list-item-container-color: var(--secondary-container);
  --m3e-list-item-label-text-color: var(--on-secondary-container);
  --m3e-list-item-supporting-text-color: var(--on-secondary-container);
  --m3e-list-item-leading-color: var(--on-secondary-container);
  --m3e-list-item-trailing-color: var(--on-secondary-container);
}

.ch-item.clickable:focus-visible {
  outline-offset: -2px;
}

.ch-item.is-busy .ch-path,
.ch-item.is-busy .ch-meta {
  opacity: 0.55;
}

.ch-path {
  display: block;
  width: 100%;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.ch-meta {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 6px;
  min-width: 0;
}

.ch-status {
  flex: none;
  width: 16px;
  text-align: center;
  font-size: 11px;
  line-height: 16px;
  font-weight: 700;
}

.ch-status.st-add { color: var(--ok); }
.ch-status.st-mod { color: var(--warn); }
.ch-status.st-del { color: var(--error); }
.ch-status.st-ren { color: var(--primary); }
.ch-status.st-untracked { color: var(--tertiary); }

.ch-sector {
  flex: 0 1 auto;
  max-width: 96px;
  padding: 0 6px;
  border-radius: var(--r-full);
  background: var(--surface-container-high);
  color: var(--on-surface-variant);
  font-size: 11px;
  line-height: 16px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ch-stat {
  flex: none;
  display: inline-flex;
  gap: 4px;
  font-size: 11px;
}

.ch-stat .add {
  color: var(--ok);
}

.ch-stat .del {
  color: var(--error);
}

.ch-actions {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.ch-capped {
  margin: 0;
  padding: 0 4px;
  color: var(--on-surface-variant);
}

.ch-diff {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.ch-diff-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  line-height: 18px;
}

.ch-diff-head > .material-symbols-rounded {
  font-size: 17px;
  color: var(--on-surface-variant);
}

.ch-diff-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  user-select: text;
}

.ch-diff :deep(.diff-body) {
  max-height: 300px;
}

.ch-stash {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding-top: 8px;
  border-top: 1px solid var(--outline-variant);
}

.ch-stash-head {
  --m3e-list-item-three-line-top-space: 10px;
  --m3e-list-item-three-line-bottom-space: 12px;
}

.ch-stash-form {
  display: flex;
  align-items: flex-end;
  flex-wrap: wrap;
  gap: 8px;
  width: 100%;
  min-width: 0;
}

.ch-stash-field {
  flex: 1 1 200px;
  min-width: 0;
}

.ch-stash-item {
  min-width: 0;
}

.ch-stash-item.is-busy .ch-stash-ref,
.ch-stash-item.is-busy .ch-stash-msg {
  opacity: 0.55;
}

.ch-stash-ic {
  font-size: 20px;
}

.ch-stash-ref {
  display: block;
  width: 100%;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 600;
  color: var(--primary);
}

.ch-stash-msg {
  display: block;
  width: 100%;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ch-quiet {
  margin: 0;
  padding: 0 16px;
  color: var(--on-surface-variant);
}

.ch-branch-files {
  max-height: 340px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.spin {
  animation: ch-spin 0.9s linear infinite;
}

@keyframes ch-spin {
  to { transform: rotate(360deg); }
}

@media (prefers-reduced-motion: reduce) {
  .spin { animation: none; }
}
</style>