import { ago, fullTime } from "./useClock.js";
import { shortHash } from "../gitGraph.js";
import { useBranchesCore } from "./branches/core.js";
import { useBranchesLists } from "./branches/lists.js";
import { useBranchesGates } from "./branches/gates.js";
import { useBranchesResolve } from "./branches/resolve.js";
import { useBranchesGraph } from "./branches/graph.js";
import { useBranchesWorkspace } from "./branches/workspace.js";
import { useBranchesGitOps } from "./branches/gitops.js";
import { useBranchesLifecycle } from "./branches/lifecycle.js";

/* 分支视图：薄壳，按职责聚合 branches/ 下各子模块并保持原有返回面 */
export function useBranchesView() {
  const S = {};
  Object.assign(S, useBranchesCore());
  Object.assign(S, useBranchesLists(S));
  Object.assign(S, useBranchesGates(S));
  Object.assign(S, useBranchesResolve(S));
  Object.assign(S, useBranchesGraph(S));
  Object.assign(S, useBranchesWorkspace(S));
  Object.assign(S, useBranchesGitOps(S));
  Object.assign(S, useBranchesLifecycle(S));

  /* ---- 模板写回 setter（避免解构 ref 后模板直接赋值） ---- */
  const setSearch = (v) => { S.search.value = v; };
  const setCommitMessage = (v) => { S.commitMessage.value = v; };
  const setStashNote = (v) => { S.stashNote.value = v; };
  const setConfirmDel = (v) => { S.confirmDel.value = v; };
  const setGateDlg = (v) => { S.gateDlg.value = v; };
  const setBranchDlg = (v) => { S.branchDlg.value = v; };
  const setRenameDlg = (v) => { S.renameDlg.value = v; };
  const setTagDlg = (v) => { S.tagDlg.value = v; };
  const setTagDelDlg = (v) => { S.tagDelDlg.value = v; };
  const setDiscardTarget = (v) => { S.discardTarget.value = v; };
  const setStashDropDlg = (v) => { S.stashDropDlg.value = v; };
  const setConfirmGit = (v) => { S.confirmGit.value = v; };
  const setResetDlg = (v) => { S.resetDlg.value = v; };
  const setGateWarn = (v) => { S.gateWarn.value = v; };
  const setMergeDlg = (v) => { S.mergeDlg.value = v; };
  const setDispatchFor = (v) => { S.dispatchFor.value = v; };
  const setGateFormField = (key, v) => { if (S.gateForm.value) S.gateForm.value[key] = v; };
  const setBranchDlgField = (key, v) => { if (S.branchDlg.value) S.branchDlg.value[key] = v; };
  const setRenameDlgField = (key, v) => { if (S.renameDlg.value) S.renameDlg.value[key] = v; };
  const setTagDlgField = (key, v) => { if (S.tagDlg.value) S.tagDlg.value[key] = v; };
  const setResetDlgField = (key, v) => { if (S.resetDlg.value) S.resetDlg.value[key] = v; };

  return {
    ...S,
    /* 原文件中的普通 let 标志（集中在 S.flags 上） */
    resolvePoll: S.flags.resolvePoll,
    pageActive: S.flags.pageActive,
    activatedOnce: S.flags.activatedOnce,
    gitReqSeq: S.flags.gitReqSeq,
    graphSeq: S.flags.graphSeq,
    detailSeq: S.flags.detailSeq,
    wsSeq: S.flags.wsSeq,
    wsReq: S.flags.wsReq,
    lastGitSig: S.flags.lastGitSig,
    syncing: S.flags.syncing,
    /* 透传的工具函数 */
    ago,
    fullTime,
    shortHash,
    /* 模板写回 setter */
    setSearch,
    setCommitMessage,
    setStashNote,
    setConfirmDel,
    setGateDlg,
    setBranchDlg,
    setRenameDlg,
    setTagDlg,
    setTagDelDlg,
    setDiscardTarget,
    setStashDropDlg,
    setConfirmGit,
    setResetDlg,
    setGateWarn,
    setMergeDlg,
    setDispatchFor,
    setGateFormField,
    setBranchDlgField,
    setRenameDlgField,
    setTagDlgField,
    setResetDlgField,
  };
}
