import { ref, computed } from "vue";
import {
  gitErrorText,
  gitMessage,
  gitBranchCreate,
  gitBranchSwitch,
  gitBranchRename,
  gitFetch,
  gitPull,
  gitPush,
  gitTagCreate,
  gitTagDelete,
  gitCherryPick,
  gitRevert,
  gitReset,
} from "../../gitRepo.js";
import { shortHash } from "../../gitGraph.js";
import { showError, showSnackbar } from "../useSnackbar.js";

/* 分支视图：分支 / 标签写操作、远端同步、历史改写与剪贴板 */
export function useBranchesGitOps(S) {
  const {
    proj, isExtended, currentBranchName, mainBranchName, localBranches, remoteBranches,
    tagRefs, sel, merging, deleting, selectedKey,
  } = S;

  const switchBusy = ref("");
  const remoteBusy = ref("");
  const renameBusy = ref(false);
  const tagDelBusy = ref(false);
  const syncBusy = ref("");
  const historyBusy = ref(false);

  const branchDlg = ref(null);
  const renameDlg = ref(null);
  const tagDlg = ref(null);
  const tagDelDlg = ref(null);
  const confirmGit = ref(null);
  const resetDlg = ref(null);

  const startOptions = computed(() => {
    const out = [];
    const seen = new Set();
    const push = (value, label) => {
      if (!value || seen.has(value)) return;
      seen.add(value);
      out.push({ value, label });
    };
    for (const r of localBranches.value) push(r.name, `${r.name}${r.current || r.name === currentBranchName.value ? "（当前）" : ""}`);
    for (const r of remoteBranches.value) push(r.fullName || r.name, `远端 · ${r.name}`);
    for (const r of tagRefs.value) push(r.fullName || r.name, `标签 · ${r.name}`);
    if (currentBranchName.value) push(currentBranchName.value, `${currentBranchName.value}（当前）`);
    push("HEAD", "HEAD（当前提交）");
    return out;
  });

  function openNewBranch(start = "") {
    if (!isExtended.value) {
      showError("当前版本不支持新建分支");
      return;
    }
    const fallback = currentBranchName.value || mainBranchName.value || "HEAD";
    branchDlg.value = { name: "", start: start || fallback, checkout: true, busy: false };
  }

  function validBranchName(name) {
    if (!name) return "请输入分支名";
    if (/\s/.test(name)) return "分支名不能包含空格";
    if (name.startsWith("-") || name.startsWith("/") || name.endsWith("/") || name.includes("..")) return "分支名格式不正确";
    return "";
  }

  async function submitNewBranch() {
    const d = branchDlg.value;
    if (!d || d.busy) return;
    if (!isExtended.value) {
      showError("当前版本不支持新建分支");
      return;
    }
    const name = d.name.trim();
    const invalid = validBranchName(name);
    if (invalid) {
      showError(invalid);
      return;
    }
    if (localBranches.value.some((b) => b.name === name)) {
      showError("同名本地分支已存在");
      return;
    }
    d.busy = true;
    try {
      const res = await gitBranchCreate(proj.root, name, d.start || null, d.checkout);
      branchDlg.value = null;
      showSnackbar(gitMessage(res, d.checkout ? `已创建并切换到 ${name}` : `已创建分支 ${name}`));
      await S.refresh({ recheck: true });
      selectedKey.value = `b:${name}`;
    } catch (e) {
      showError(gitErrorText(e, "创建分支失败"));
      if (branchDlg.value) branchDlg.value.busy = false;
    }
  }

  async function switchToBranch(name) {
    if (!name) return;
    if (!isExtended.value) {
      showError("当前版本不支持切换分支");
      return;
    }
    if (switchBusy.value || merging.value || deleting.value) return;
    switchBusy.value = name;
    try {
      const res = await gitBranchSwitch(proj.root, name);
      showSnackbar(gitMessage(res, `已切换到 ${name}`));
      await S.refresh({ recheck: true });
      selectedKey.value = `b:${name}`;
    } catch (e) {
      showError(gitErrorText(e, "切换分支失败"));
    } finally {
      switchBusy.value = "";
    }
  }

  async function checkoutRemote(r) {
    if (!r) return;
    if (!isExtended.value) {
      showError("当前版本不支持检出远端分支");
      return;
    }
    if (remoteBusy.value) return;
    const full = String(r.name || "");
    const local = full.includes("/") ? full.split("/").slice(1).join("/") : full;
    if (!local) {
      showError("无法从远端引用推导本地分支名");
      return;
    }
    if (localBranches.value.some((b) => b.name === local)) {
      await switchToBranch(local);
      return;
    }
    remoteBusy.value = r.fullName || r.name;
    try {
      const res = await gitBranchCreate(proj.root, local, r.fullName || r.name, true);
      showSnackbar(gitMessage(res, `已检出为本地分支 ${local}`));
      await S.refresh({ recheck: true });
      selectedKey.value = `b:${local}`;
    } catch (e) {
      showError(gitErrorText(e, "检出远端分支失败"));
    } finally {
      remoteBusy.value = "";
    }
  }

  function openRenameDlg(name) {
    if (!name) return;
    if (!isExtended.value) {
      showError("当前版本不支持重命名分支");
      return;
    }
    renameDlg.value = { oldName: name, name, busy: false };
  }

  async function submitRename() {
    const d = renameDlg.value;
    if (!d || d.busy) return;
    if (!isExtended.value) {
      showError("当前版本不支持重命名分支");
      return;
    }
    const next = d.name.trim();
    const invalid = validBranchName(next);
    if (invalid) {
      showError(invalid);
      return;
    }
    if (next === d.oldName) {
      renameDlg.value = null;
      return;
    }
    if (localBranches.value.some((b) => b.name === next)) {
      showError("同名本地分支已存在");
      return;
    }
    d.busy = true;
    try {
      const res = await gitBranchRename(proj.root, d.oldName, next);
      const old = d.oldName;
      renameDlg.value = null;
      showSnackbar(gitMessage(res, `已重命名：${old} → ${next}`));
      await S.refresh({ recheck: true });
      selectedKey.value = `b:${next}`;
    } catch (e) {
      showError(gitErrorText(e, "重命名失败"));
      if (renameDlg.value) renameDlg.value.busy = false;
    }
  }

  function openTagDlg(target = "HEAD") {
    if (!isExtended.value) {
      showError("当前版本不支持新建标签");
      return;
    }
    tagDlg.value = { name: "", target: target || "HEAD", busy: false };
  }

  async function submitTag() {
    const d = tagDlg.value;
    if (!d || d.busy) return;
    if (!isExtended.value) {
      showError("当前版本不支持新建标签");
      return;
    }
    const name = d.name.trim();
    if (!name) {
      showError("请输入标签名");
      return;
    }
    if (/\s/.test(name)) {
      showError("标签名不能包含空格");
      return;
    }
    if (tagRefs.value.some((t) => t.name === name)) {
      showError("同名标签已存在");
      return;
    }
    d.busy = true;
    try {
      const res = await gitTagCreate(proj.root, name, d.target || "HEAD");
      tagDlg.value = null;
      showSnackbar(gitMessage(res, `已创建标签 ${name}`));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "创建标签失败"));
      if (tagDlg.value) tagDlg.value.busy = false;
    }
  }

  function askDeleteTag(name) {
    if (!name) return;
    if (!isExtended.value) {
      showError("当前版本不支持删除标签");
      return;
    }
    tagDelDlg.value = { name };
  }

  async function confirmDeleteTag() {
    const d = tagDelDlg.value;
    if (!d || tagDelBusy.value) return;
    if (!isExtended.value) {
      showError("当前版本不支持删除标签");
      return;
    }
    tagDelBusy.value = true;
    try {
      const res = await gitTagDelete(proj.root, d.name);
      tagDelDlg.value = null;
      showSnackbar(gitMessage(res, `已删除标签 ${d.name}`));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "删除标签失败"));
    } finally {
      tagDelBusy.value = false;
    }
  }

  function tagTargetLabel(target) {
    const t = String(target || "HEAD");
    if (/^[0-9a-f]{7,40}$/i.test(t)) return shortHash(t);
    return t;
  }

  /* ---------- 远端同步 / 历史改写 ---------- */
  async function doFetch() {
    if (!isExtended.value) {
      showError("当前版本不支持 Fetch");
      return;
    }
    if (syncBusy.value) return;
    syncBusy.value = "fetch";
    try {
      const res = await gitFetch(proj.root, null);
      showSnackbar(gitMessage(res, "已获取远端更新"));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "获取远端更新失败"));
    } finally {
      syncBusy.value = "";
    }
  }

  async function doPull() {
    if (!isExtended.value) {
      showError("当前版本不支持拉取");
      return;
    }
    if (syncBusy.value) return;
    syncBusy.value = "pull";
    try {
      const res = await gitPull(proj.root);
      showSnackbar(gitMessage(res, "已拉取远端更新"));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "拉取失败"));
    } finally {
      syncBusy.value = "";
    }
  }

  async function doPush() {
    if (!isExtended.value) {
      showError("当前版本不支持推送");
      return;
    }
    if (syncBusy.value) return;
    const s = sel.value;
    const b = s?.kind === "branch" ? s.ref : localBranches.value.find((r) => r.current || r.name === currentBranchName.value) || null;
    const name = b?.name || currentBranchName.value;
    if (!name) {
      showError("没有可推送的本地分支");
      return;
    }
    const setUpstream = !b?.upstream;
    syncBusy.value = "push";
    try {
      const res = await gitPush(proj.root, name, setUpstream);
      showSnackbar(gitMessage(res, setUpstream ? "已推送并设置上游" : "已推送"));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "推送失败"));
    } finally {
      syncBusy.value = "";
    }
  }

  function handleGraphAction(action, hash) {
    if (!hash) return;
    if (action === "tag") {
      openTagDlg(hash);
      return;
    }
    if (!isExtended.value) {
      showError("当前版本不支持该操作");
      return;
    }
    if (action === "cherry-pick") {
      confirmGit.value = {
        type: "cherry-pick",
        hash,
        title: "Cherry-pick 提交",
        text: `将提交 ${shortHash(hash)} 应用到当前分支 ${currentBranchName.value || ""}。`,
        confirmLabel: "Cherry-pick",
      };
    } else if (action === "revert") {
      confirmGit.value = {
        type: "revert",
        hash,
        title: "Revert 提交",
        text: `在当前分支创建一个反向提交，撤销 ${shortHash(hash)} 的改动。`,
        confirmLabel: "Revert",
      };
    } else if (action === "reset") {
      resetDlg.value = { hash, mode: "soft", busy: false };
    }
  }

  async function runConfirmGit() {
    const d = confirmGit.value;
    if (!d || historyBusy.value) return;
    if (!isExtended.value) {
      showError("当前版本不支持该操作");
      return;
    }
    historyBusy.value = true;
    try {
      const res = d.type === "cherry-pick" ? await gitCherryPick(proj.root, d.hash) : await gitRevert(proj.root, d.hash);
      confirmGit.value = null;
      showSnackbar(gitMessage(res, d.type === "cherry-pick" ? "已 cherry-pick" : "已 revert"));
      await S.refresh({ recheck: true });
    } catch (e) {
      confirmGit.value = null;
      showError(gitErrorText(e, d.type === "cherry-pick" ? "Cherry-pick 失败" : "Revert 失败"));
    } finally {
      historyBusy.value = false;
    }
  }

  async function submitReset() {
    const d = resetDlg.value;
    if (!d || d.busy) return;
    if (!isExtended.value) {
      showError("当前版本不支持 Reset");
      return;
    }
    d.busy = true;
    try {
      const res = await gitReset(proj.root, d.hash, d.mode);
      const mode = d.mode;
      resetDlg.value = null;
      showSnackbar(gitMessage(res, `已 ${mode} 重置到 ${shortHash(d.hash)}`));
      await S.refresh({ recheck: true });
    } catch (e) {
      showError(gitErrorText(e, "Reset 失败"));
      if (resetDlg.value) resetDlg.value.busy = false;
    }
  }

  async function copyText(text, label = "内容") {
    const val = String(text || "");
    if (!val) return;
    try {
      if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(val);
      else throw new Error("clipboard unavailable");
      showSnackbar(`${label}已复制`);
    } catch (_) {
      showError("复制失败");
    }
  }

  function pathSegs(p) {
    if (!p) return [];
    return String(p).match(/[^/]+\/?|\//g) || [String(p)];
  }

  return {
    switchBusy, remoteBusy, renameBusy, tagDelBusy, syncBusy, historyBusy,
    branchDlg, renameDlg, tagDlg, tagDelDlg, confirmGit, resetDlg,
    startOptions, openNewBranch, validBranchName, submitNewBranch, switchToBranch, checkoutRemote,
    openRenameDlg, submitRename, openTagDlg, submitTag, askDeleteTag, confirmDeleteTag, tagTargetLabel,
    doFetch, doPull, doPush, handleGraphAction, runConfirmGit, submitReset,
    copyText, pathSegs,
  };
}
