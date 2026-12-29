import { ref, computed } from "vue";
import {
  gitErrorText,
  loadFileDiff,
  gitStagePaths,
  gitUnstagePaths,
  gitDiscardPaths,
  gitCommitStaged,
  gitStashPush,
  gitStashPop,
  gitStashDrop,
  gitMessage,
} from "../../gitRepo.js";
import { showError, showSnackbar } from "../useSnackbar.js";

/* 分支视图：工作区更改、暂存 / 取消暂存、提交与 Stash */
export function useBranchesWorkspace(S) {
  const {
    proj, sel, localBranches, currentBranchName, mainBranchName, isExtended,
    info, taskFor, repoState, selectedChange,
  } = S;

  const commitMessage = ref("");
  const stashNote = ref("");
  const wsBusy = ref({});

  const changesBranch = computed(() => {
    const s = sel.value;
    if (!s) return null;
    if (s.kind === "branch") return s.ref;
    if (s.kind === "history") {
      const name = s.task?.branch || "";
      const found = localBranches.value.find((r) => r.name === name);
      if (found) return found;
      return {
        kind: "branch",
        name,
        fullName: `refs/heads/${name}`,
        current: !!name && name === currentBranchName.value,
        aheadBase: mainBranchName.value,
        isTask: name.startsWith("task/"),
        files: [],
      };
    }
    return null;
  });

  const changesRefInfo = computed(() => {
    const name = changesBranch.value?.name;
    if (!name) return null;
    return localBranches.value.find((r) => r.name === name) || changesBranch.value;
  });

  const branchFilesFallback = computed(() => {
    const name = changesBranch.value?.name;
    if (!name) return [];
    const out = [];
    const seen = new Set();
    for (const sec of info.value?.sectors || []) {
      for (const t of sec.tasks || []) {
        if (t.branch !== name) continue;
        for (const f of t.files || []) {
          const path = typeof f === "string" ? f : String(f?.path || f?.file || "");
          if (!path || seen.has(path)) continue;
          seen.add(path);
          out.push({
            path,
            status: typeof f === "object" ? String(f?.status || "") : "",
            sector: sec.name || sec.id || "",
          });
        }
      }
    }
    const task = sel.value?.kind === "history" ? sel.value.task : taskFor(name);
    if (task && !out.length) {
      for (const f of task.files || []) {
        const path = typeof f === "string" ? f : String(f?.path || f?.file || "");
        if (path && !seen.has(path)) {
          seen.add(path);
          out.push({ path, status: "", sector: "" });
        }
      }
    }
    return out;
  });

  function setPathsBusy(paths, staged, on) {
    const next = { ...(wsBusy.value.paths || {}) };
    for (const p of paths) {
      const k = `${staged ? 1 : 0}|${p}`;
      if (on) next[k] = true;
      else delete next[k];
    }
    wsBusy.value = { ...wsBusy.value, paths: next };
  }

  function setStashBusy(ref, on) {
    const next = { ...(wsBusy.value.stashes || {}) };
    if (on) next[ref] = true;
    else delete next[ref];
    wsBusy.value = { ...wsBusy.value, stashes: next };
  }

  function closeWorkspaceDiff() {
    S.flags.wsSeq++;
    selectedChange.value = null;
  }

  function onChangesFileClick(c) {
    if (!isExtended.value || !c?.path) return;
    if (selectedChange.value && selectedChange.value.path === c.path && selectedChange.value.staged === !!c.staged) {
      closeWorkspaceDiff();
      return;
    }
    const seq = ++S.flags.wsSeq;
    selectedChange.value = { path: c.path, staged: !!c.staged, loading: true, diff: "", error: "" };
    loadFileDiff(proj.root, c.path, !!c.staged)
      .then((diff) => {
        if (seq !== S.flags.wsSeq) return;
        selectedChange.value = { ...selectedChange.value, loading: false, diff: diff || "", error: "" };
      })
      .catch((e) => {
        if (seq !== S.flags.wsSeq) return;
        selectedChange.value = { ...selectedChange.value, loading: false, diff: "", error: gitErrorText(e, "读取差异失败") };
      });
  }

  async function stagePaths(paths) {
    const list = (Array.isArray(paths) ? paths : [paths]).filter(Boolean);
    if (!list.length) return;
    if (!isExtended.value) {
      showError("当前版本不支持暂存");
      return;
    }
    if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
    setPathsBusy(list, false, true);
    try {
      await gitStagePaths(proj.root, list);
      if (selectedChange.value && list.includes(selectedChange.value.path)) closeWorkspaceDiff();
      await S.refresh();
    } catch (e) {
      showError(gitErrorText(e, "暂存失败"));
    } finally {
      setPathsBusy(list, false, false);
    }
  }

  async function unstagePaths(paths) {
    const list = (Array.isArray(paths) ? paths : [paths]).filter(Boolean);
    if (!list.length) return;
    if (!isExtended.value) {
      showError("当前版本不支持取消暂存");
      return;
    }
    if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
    setPathsBusy(list, true, true);
    try {
      await gitUnstagePaths(proj.root, list);
      if (selectedChange.value && list.includes(selectedChange.value.path)) closeWorkspaceDiff();
      await S.refresh();
    } catch (e) {
      showError(gitErrorText(e, "取消暂存失败"));
    } finally {
      setPathsBusy(list, true, false);
    }
  }

  async function stageAll(items) {
    if (!isExtended.value) {
      showError("当前版本不支持暂存");
      return;
    }
    if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
    const changes = repoState.value.changes || [];
    const list = Array.isArray(items) && items.length
      ? items.map((c) => c.path).filter(Boolean)
      : changes.filter((c) => c.staged !== true).map((c) => c.path).filter(Boolean);
    if (!list.length) return;
    const nextPaths = { ...(wsBusy.value.paths || {}) };
    for (const p of list) nextPaths[`0|${p}`] = true;
    wsBusy.value = { ...wsBusy.value, stageAll: true, paths: nextPaths };
    try {
      await gitStagePaths(proj.root, list);
      closeWorkspaceDiff();
      await S.refresh();
    } catch (e) {
      showError(gitErrorText(e, "暂存失败"));
    } finally {
      wsBusy.value = { ...wsBusy.value, stageAll: false, paths: {} };
    }
  }

  async function unstageAll() {
    if (!isExtended.value) {
      showError("当前版本不支持取消暂存");
      return;
    }
    if (wsBusy.value.stageAll || wsBusy.value.unstageAll || wsBusy.value.commit) return;
    const list = (repoState.value.changes || []).filter((c) => c.staged === true).map((c) => c.path).filter(Boolean);
    if (!list.length) return;
    const nextPaths = { ...(wsBusy.value.paths || {}) };
    for (const p of list) nextPaths[`1|${p}`] = true;
    wsBusy.value = { ...wsBusy.value, unstageAll: true, paths: nextPaths };
    try {
      await gitUnstagePaths(proj.root, list);
      closeWorkspaceDiff();
      await S.refresh();
    } catch (e) {
      showError(gitErrorText(e, "取消暂存失败"));
    } finally {
      wsBusy.value = { ...wsBusy.value, unstageAll: false, paths: {} };
    }
  }

  const discardTarget = ref(null);
  const discardBusy = ref(false);

  function askDiscard(changes) {
    const items = Array.isArray(changes) ? changes : changes ? [changes] : [];
    if (!items.length) return;
    if (!isExtended.value) {
      showError("当前版本不支持丢弃更改");
      return;
    }
    discardTarget.value = { items };
  }

  async function confirmDiscard() {
    const d = discardTarget.value;
    if (!d || discardBusy.value) return;
    if (!isExtended.value) {
      showError("当前版本不支持丢弃更改");
      return;
    }
    discardBusy.value = true;
    const list = d.items.map((c) => c.path).filter(Boolean);
    try {
      await gitDiscardPaths(proj.root, list);
      discardTarget.value = null;
      closeWorkspaceDiff();
      showSnackbar(`已丢弃 ${list.length} 个文件的改动`);
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "丢弃更改失败"));
    } finally {
      discardBusy.value = false;
    }
  }

  async function doCommit() {
    if (!isExtended.value) {
      showError("当前版本不支持提交");
      return;
    }
    if (wsBusy.value.commit) return;
    const msg = commitMessage.value.trim();
    if (!msg) {
      showError("请填写提交信息");
      return;
    }
    wsBusy.value = { ...wsBusy.value, commit: true };
    try {
      const res = await gitCommitStaged(proj.root, msg);
      commitMessage.value = "";
      closeWorkspaceDiff();
      showSnackbar(gitMessage(res, "已提交"));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "提交失败"));
    } finally {
      wsBusy.value = { ...wsBusy.value, commit: false };
    }
  }

  async function pushStash() {
    if (!isExtended.value) {
      showError("当前版本不支持 Stash");
      return;
    }
    if (wsBusy.value.stashPush) return;
    wsBusy.value = { ...wsBusy.value, stashPush: true };
    try {
      const res = await gitStashPush(proj.root, stashNote.value.trim());
      stashNote.value = "";
      showSnackbar(gitMessage(res, "已暂存到 Stash"));
      closeWorkspaceDiff();
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "Stash 失败"));
    } finally {
      wsBusy.value = { ...wsBusy.value, stashPush: false };
    }
  }

  async function popStash(s) {
    if (!isExtended.value) {
      showError("当前版本不支持恢复 Stash");
      return;
    }
    const key = s?.ref || "stash@{0}";
    if (wsBusy.value.stashes?.[key]) return;
    setStashBusy(key, true);
    try {
      const res = await gitStashPop(proj.root, s?.ref || null);
      showSnackbar(gitMessage(res, `已恢复 ${key}`));
      closeWorkspaceDiff();
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "恢复 Stash 失败"));
    } finally {
      setStashBusy(key, false);
    }
  }

  const stashDropDlg = ref(null);

  function askDropStash(s) {
    if (!s) return;
    if (!isExtended.value) {
      showError("当前版本不支持删除 Stash");
      return;
    }
    stashDropDlg.value = s;
  }

  async function confirmDropStash() {
    const s = stashDropDlg.value;
    if (!s) return;
    const key = s.ref || "stash@{0}";
    if (wsBusy.value.stashes?.[key]) return;
    setStashBusy(key, true);
    try {
      const res = await gitStashDrop(proj.root, s.ref || null);
      stashDropDlg.value = null;
      showSnackbar(gitMessage(res, `已删除 ${key}`));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "删除 Stash 失败"));
    } finally {
      setStashBusy(key, false);
    }
  }

  return {
    commitMessage, stashNote, wsBusy, selectedChange,
    changesBranch, changesRefInfo, branchFilesFallback,
    setPathsBusy, setStashBusy, closeWorkspaceDiff, onChangesFileClick,
    stagePaths, unstagePaths, stageAll, unstageAll,
    discardTarget, discardBusy, askDiscard, confirmDiscard,
    doCommit, pushStash, popStash, stashDropDlg, askDropStash, confirmDropStash,
  };
}
