import { invoke } from "@tauri-apps/api/core";

/* Git 数据与操作的前端适配层。
   后端优先调用引用方案里约定的 Tauri 命令（repo_refs / repo_state / commit_graph / commit_detail 等）；
   如果当前后端还没实现这些命令，就自动降级到项目扫描缓存里已有的分支、改动和提交数据，只做只读展示。 */

const missingCommands = new Set();

export class GitUnavailableError extends Error {
  constructor(command) {
    super(`当前后端未提供此操作（缺少 ${command} 命令）`);
    this.name = "GitUnavailableError";
    this.command = command;
  }
}

export function isCommandMissingError(err) {
  const msg = String(err?.message || err || "");
  return /command\s+\S+\s+not found|unknown command|no such command|not registered/i.test(msg);
}

export function gitErrorText(err, fallback = "操作失败") {
  if (err instanceof GitUnavailableError) return err.message;
  const msg = String(err?.message || err || "").trim();
  return msg || fallback;
}

export function gitCommandMissing(command) {
  return missingCommands.has(command);
}

async function callGit(command, args) {
  try {
    return await invoke(command, args);
  } catch (err) {
    if (isCommandMissingError(err)) {
      missingCommands.add(command);
      throw new GitUnavailableError(command);
    }
    throw err;
  }
}

/* ---------- 数据归一化 ---------- */

function asArray(v) {
  if (Array.isArray(v)) return v;
  if (v == null) return [];
  return [v];
}

function toTime(v) {
  const n = Number(v);
  if (!Number.isFinite(n) || n <= 0) return 0;
  return n > 1e12 ? Math.round(n / 1000) : Math.round(n);
}

function toNum(v, fallback = null) {
  if (v == null || v === "") return fallback;
  const n = Number(v);
  return Number.isFinite(n) ? n : fallback;
}

function parseTrackText(text) {
  const s = String(text || "");
  const ahead = /ahead\s+(\d+)/i.exec(s);
  const behind = /behind\s+(\d+)/i.exec(s);
  return {
    ahead: ahead ? Number(ahead[1]) : null,
    behind: behind ? Number(behind[1]) : null,
  };
}

function normRefKind(raw, fullName) {
  const k = String(raw?.kind || raw?.type || "").toLowerCase();
  const full = String(fullName || "");
  if (k === "remote" || k === "remotes" || k === "remote-branch") return "remote";
  if (k === "tag" || k === "tags") return "tag";
  if (full.startsWith("refs/remotes/")) return "remote";
  if (full.startsWith("refs/tags/")) return "tag";
  return "branch";
}

function normalizeRef(raw, info) {
  const fullName = String(raw?.fullName || raw?.full_name || raw?.refname || raw?.ref || raw?.name || "");
  const kind = normRefKind(raw, fullName);
  let name = String(raw?.name || raw?.short || fullName || "");
  if (fullName.startsWith("refs/heads/")) name = name || fullName.slice("refs/heads/".length);
  if (fullName.startsWith("refs/remotes/")) name = name || fullName.slice("refs/remotes/".length);
  if (fullName.startsWith("refs/tags/")) name = name || fullName.slice("refs/tags/".length);
  if (kind === "branch" && fullName.startsWith("refs/heads/") && raw?.name) {
    name = String(raw.name).replace(/^refs\/heads\//, "");
  }
  const track = parseTrackText(raw?.track || raw?.tracking || raw?.upstream_track || raw?.ab);
  const ahead = toNum(raw?.ahead ?? raw?.ahead_count ?? raw?.aheadCount, track.ahead);
  const behind = toNum(raw?.behind ?? raw?.behind_count ?? raw?.behindCount, track.behind);
  const upstream = String(raw?.upstream || raw?.upstream_ref || raw?.upstreamRef || raw?.remote_tracking || "");
  const current = !!(raw?.current ?? raw?.is_current ?? raw?.isCurrent ?? raw?.head);
  const currentBranch = info?.branch || "";
  const isCurrent = kind === "branch" && (current || (raw?.name && name === currentBranch && !raw?.current && raw?.current !== false && raw?.is_current !== false));
  const hash = String(raw?.hash || raw?.oid || raw?.sha || raw?.commit || raw?.objectname || "");
  return {
    id: `${kind}:${fullName || name}`,
    kind,
    name,
    fullName: fullName || (kind === "branch" ? `refs/heads/${name}` : kind === "tag" ? `refs/tags/${name}` : name),
    isTask: kind === "branch" && name.startsWith("task/"),
    current: kind === "branch" ? isCurrent : false,
    hash,
    ahead: kind === "branch" || kind === "remote" ? ahead : null,
    behind: kind === "branch" || kind === "remote" ? behind : null,
    aheadBase: String(raw?.ahead_base || raw?.aheadBase || upstream || info?.main_branch || "main"),
    upstream,
    subject: String(raw?.subject || raw?.commit_subject || ""),
    time: toTime(raw?.time ?? raw?.commit_time ?? raw?.timestamp ?? 0),
    author: String(raw?.author || raw?.commit_author || ""),
    worktree: String(raw?.worktree || raw?.worktree_path || ""),
    changed: toNum(raw?.changed ?? raw?.changed_files ?? raw?.changedFiles, null),
    files: asArray(raw?.files || raw?.changed_files_list || []).map((f) => normFileEntry(f)),
  };
}

function normFileEntry(f) {
  if (typeof f === "string") return { path: f, status: "", additions: null, deletions: null, sector: "" };
  return {
    path: String(f?.path || f?.file || f?.name || ""),
    oldPath: String(f?.old_path || f?.oldPath || f?.from || ""),
    status: String(f?.status || f?.code || f?.state || ""),
    staged: f?.staged == null ? null : !!f.staged,
    untracked: !!(f?.untracked ?? (f?.status === "U" || f?.status === "??")),
    additions: toNum(f?.additions ?? f?.add ?? f?.insertions, null),
    deletions: toNum(f?.deletions ?? f?.del ?? f?.removals, null),
    sector: String(f?.sector || f?.sector_name || f?.sectorName || ""),
    diff: typeof (f?.diff ?? f?.patch) === "string" ? (f.diff ?? f.patch) : "",
  };
}

export function fallbackRefs(info) {
  if (!info?.is_git) return [];
  const main = info.main_branch || "main";
  const list = asArray(info.branches).map((b) => {
    const name = String(b?.name || "");
    const current = name === info.branch;
    return {
      id: `branch:refs/heads/${name}`,
      kind: "branch",
      name,
      fullName: `refs/heads/${name}`,
      isTask: name.startsWith("task/"),
      current,
      hash: "",
      ahead: toNum(b?.ahead, 0),
      behind: null,
      aheadBase: main,
      upstream: "",
      subject: String(b?.subject || ""),
      time: toTime(b?.time ?? 0),
      author: "",
      worktree: String(b?.worktree || ""),
      changed: toNum(b?.changed, null),
      files: [],
    };
  });
  if (info.branch && !list.some((r) => r.name === info.branch)) {
    list.unshift({
      id: `branch:refs/heads/${info.branch}`,
      kind: "branch",
      name: info.branch,
      fullName: `refs/heads/${info.branch}`,
      isTask: info.branch.startsWith("task/"),
      current: true,
      hash: info.head || "",
      ahead: 0,
      behind: null,
      aheadBase: main,
      upstream: "",
      subject: info.head_subject || "",
      time: toTime(info.head_time ?? 0),
      author: info.head_author || "",
      worktree: "",
      changed: 0,
      files: [],
    });
  }
  return list;
}

export function fallbackState(info) {
  const changes = [];
  for (const sec of asArray(info?.sectors)) {
    for (const f of asArray(sec?.dirty)) {
      changes.push({
        path: String(f),
        oldPath: "",
        status: "M",
        staged: null,
        untracked: false,
        additions: null,
        deletions: null,
        sector: sec?.name || sec?.id || "",
        diff: "",
      });
    }
  }
  return {
    current: info?.branch || "",
    detached: false,
    head: info?.head || "",
    dirty_total: toNum(info?.dirty_total, changes.length) ?? changes.length,
    dirty_capped: (info?.dirty_total || 0) > changes.length,
    changes,
    stashes: [],
    merging: false,
    rebasing: false,
    cherry_picking: false,
  };
}

function normalizeState(raw, info) {
  const out = fallbackState({ ...info, dirty_total: 0, sectors: [] });
  out.current = String(raw?.current || raw?.branch || info?.branch || "");
  out.detached = !!(raw?.detached ?? raw?.is_detached ?? false);
  out.head = String(raw?.head || raw?.head_hash || info?.head || "");
  out.merging = !!(raw?.merging ?? raw?.merge_in_progress ?? raw?.is_merging ?? false);
  out.rebasing = !!(raw?.rebasing ?? raw?.rebase_in_progress ?? false);
  out.cherry_picking = !!(raw?.cherry_picking ?? raw?.cherry_pick_in_progress ?? false);

  const changes = [];
  const pushList = (list, patch) => {
    for (const item of asArray(list)) {
      const e = normFileEntry(item);
      if (!e.path) continue;
      changes.push({ ...e, ...patch, ...(typeof item === "object" && item?.staged != null ? { staged: !!item.staged } : {}) });
    }
  };
  const rawChanges = raw?.changes || raw?.entries || raw?.files || [];
  if (asArray(rawChanges).length) {
    for (const item of asArray(rawChanges)) {
      const e = normFileEntry(item);
      if (!e.path) continue;
      const staged = typeof item === "object" && item?.staged != null ? !!item.staged : null;
      const untracked = e.untracked || /^(untracked|new)$/i.test(String(item?.category || ""));
      changes.push({ ...e, staged, untracked });
    }
  } else {
    pushList(raw?.staged || raw?.staged_files || [], { staged: true });
    pushList(raw?.unstaged || raw?.unstaged_files || raw?.modified || [], { staged: false });
    pushList(raw?.untracked || raw?.untracked_files || [], { staged: false, untracked: true, status: "U" });
  }
  const seen = new Set();
  out.changes = changes.filter((c) => {
    const k = `${c.staged}|${c.path}`;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
  out.dirty_total = toNum(raw?.dirty_total ?? raw?.dirtyTotal, out.changes.length) ?? out.changes.length;
  out.dirty_capped = false;
  out.stashes = asArray(raw?.stashes || raw?.stash || []).map((s, i) => {
    if (typeof s === "string") return { ref: `stash@{${i}}`, hash: "", message: s, time: 0 };
    return {
      ref: String(s?.ref || s?.selector || s?.name || `stash@{${i}}`),
      hash: String(s?.hash || s?.oid || ""),
      message: String(s?.message || s?.subject || s?.description || ""),
      time: toTime(s?.time ?? 0),
    };
  });
  return out;
}

export async function loadGitOverview(root, info) {
  let extended = false;
  let refsRaw = null;
  let stateRaw = null;
  let error = "";
  if (root && info?.is_git) {
    const canRefs = !gitCommandMissing("repo_refs");
    const canState = !gitCommandMissing("repo_state");
    if (canRefs || canState) {
      /* repo_refs 与 repo_state 互不依赖，并行请求省掉一次串行往返 */
      const SKIP = { __skip: true };
      const [rr, sr] = await Promise.allSettled([
        canRefs ? callGit("repo_refs", { root }) : Promise.reject(SKIP),
        canState ? callGit("repo_state", { root }) : Promise.reject(SKIP),
      ]);
      if (rr.status === "fulfilled") {
        refsRaw = rr.value;
        extended = true;
      } else if (rr.reason !== SKIP && !(rr.reason instanceof GitUnavailableError)) {
        error = gitErrorText(rr.reason, "");
      }
      if (extended) {
        if (sr.status === "fulfilled") stateRaw = sr.value;
        else if (sr.reason !== SKIP && !(sr.reason instanceof GitUnavailableError)) {
          error = error || gitErrorText(sr.reason, "");
        }
      }
    }
  }
  let refs = [];
  if (refsRaw != null) {
    const base = Array.isArray(refsRaw) ? refsRaw : refsRaw?.refs || refsRaw?.branches || [];
    refs = asArray(base).map((r) => normalizeRef(r, info));
    if (!Array.isArray(refsRaw)) {
      for (const r of asArray(refsRaw?.remotes || [])) refs.push(normalizeRef({ ...r, kind: "remote" }, info));
      for (const r of asArray(refsRaw?.tags || [])) refs.push(normalizeRef({ ...r, kind: "tag" }, info));
    }
    // 后端没标 current 时，用项目扫描结果补上
    if (info?.branch && !refs.some((r) => r.kind === "branch" && r.current)) {
      const cur = refs.find((r) => r.kind === "branch" && r.name === info.branch);
      if (cur) cur.current = true;
    }
  }
  if (!refs.length) refs = fallbackRefs(info);
  const state = stateRaw != null ? normalizeState(stateRaw, info) : fallbackState(info);
  return { extended, refs, state, error };
}

/* ---------- 提交图与提交详情 ---------- */

function normalizeCommit(raw) {
  const parents = Array.isArray(raw?.parents)
    ? raw.parents.map(String)
    : typeof raw?.parents === "string"
    ? raw.parents.split(/\s+/).filter(Boolean)
    : [];
  let refs = raw?.refs || raw?.ref_names || raw?.refNames || [];
  if (typeof refs === "string") refs = refs.split(/,\s*/).filter(Boolean);
  refs = asArray(refs).map((r) => (typeof r === "string" ? r : String(r?.name || r?.short || ""))).filter(Boolean);
  const message = String(raw?.message || raw?.body || raw?.subject || "");
  return {
    hash: String(raw?.hash || raw?.id || raw?.oid || raw?.sha || ""),
    parents,
    refs: refs.map((r) => String(r).replace(/^refs\/heads\//, "").replace(/^HEAD -> /, "")),
    author: String(raw?.author || raw?.author_name || raw?.authorName || ""),
    email: String(raw?.email || raw?.author_email || ""),
    time: toTime(raw?.time ?? raw?.timestamp ?? raw?.commit_time ?? raw?.author_time ?? 0),
    subject: String(raw?.subject || message.split(/\r?\n/)[0] || ""),
    message,
  };
}

export async function loadCommitGraph(root, revRange, { limit = 80, fallbackBranches = [], tryExtended = false } = {}) {
  if (tryExtended && root && !gitCommandMissing("commit_graph")) {
    try {
      const raw = await callGit("commit_graph", { root, revRange: revRange || "HEAD", limit });
      const list = Array.isArray(raw) ? raw : raw?.commits || raw?.graph || [];
      return { extended: true, commits: asArray(list).map(normalizeCommit), error: "" };
    } catch (err) {
      if (!(err instanceof GitUnavailableError)) {
        return { extended: false, commits: [], error: gitErrorText(err, "") };
      }
    }
  }
  // 降级：用现有 branch_log 把每个分支的提交按哈希合并
  const branches = asArray(fallbackBranches).filter(Boolean);
  if (!branches.length) return { extended: false, commits: [], error: "" };
  const results = await Promise.all(
    branches.map((b) =>
      invoke("branch_log", { root, branch: b, limit })
        .then((commits) => ({ b, commits: asArray(commits) }))
        .catch((e) => ({ b, commits: [], error: gitErrorText(e, "") }))
    )
  );
  const map = new Map();
  let lastError = "";
  for (const r of results) {
    if (r.error) lastError = r.error;
    r.commits.forEach((c, idx) => {
      const hash = String(c?.hash || "");
      if (!hash) return;
      let item = map.get(hash);
      if (!item) {
        item = { hash, parents: [], refs: idx === 0 ? [r.b] : [], author: c.author || "", email: "", time: toTime(c.time), subject: c.subject || "", message: c.subject || "" };
        map.set(hash, item);
      } else if (idx === 0 && !item.refs.includes(r.b)) {
        item.refs.push(r.b);
      }
    });
  }
  const commits = [...map.values()].sort((a, b) => (b.time || 0) - (a.time || 0));
  return { extended: false, commits, error: commits.length ? "" : lastError };
}

function normalizeDetail(raw, hash, file) {
  const files = asArray(raw?.files || raw?.changes || []).map((f) => {
    const e = normFileEntry(f);
    return { ...e, diff: e.diff || (typeof f?.patch === "string" ? f.patch : "") };
  });
  const diff = typeof raw?.diff === "string" ? raw.diff : typeof raw?.patch === "string" ? raw.patch : raw?.file_diff || "";
  let additions = toNum(raw?.additions ?? raw?.stats?.additions ?? raw?.insertions, null);
  let deletions = toNum(raw?.deletions ?? raw?.stats?.deletions ?? raw?.deletions_count, null);
  if (additions == null && deletions == null && files.length) {
    const known = files.filter((f) => f.additions != null || f.deletions != null);
    if (known.length) {
      additions = known.reduce((n, f) => n + (f.additions || 0), 0);
      deletions = known.reduce((n, f) => n + (f.deletions || 0), 0);
    }
  }
  return {
    hash: String(raw?.hash || hash || ""),
    subject: String(raw?.subject || ""),
    message: String(raw?.message || raw?.body || raw?.subject || ""),
    author: String(raw?.author || raw?.author_name || ""),
    time: toTime(raw?.time ?? raw?.timestamp ?? 0),
    parents: asArray(raw?.parents || []).map(String),
    files,
    file: String(raw?.file || raw?.path || file || ""),
    diff: String(diff || ""),
    stats: additions != null || deletions != null ? { additions: additions || 0, deletions: deletions || 0 } : null,
  };
}

export async function loadCommitDetail(root, hash, file = "") {
  const raw = await callGit("commit_detail", { root, hash, file: file || null });
  return normalizeDetail(raw, hash, file);
}

export async function loadFileDiff(root, path, staged = false) {
  const raw = await callGit("file_diff", { root, path, staged: !!staged });
  if (typeof raw === "string") return raw;
  return String(raw?.diff || raw?.patch || raw?.file_diff || "");
}

/* ---------- 写操作 ---------- */

export function gitBranchCreate(root, name, start, checkout) {
  return callGit("branch_create", { root, name, start: start || null, checkout: !!checkout });
}

export function gitBranchSwitch(root, name) {
  return callGit("branch_switch", { root, name });
}

export function gitBranchRename(root, oldName, newName) {
  return callGit("branch_rename", { root, oldName, newName });
}

export function gitFetch(root, remote = null) {
  return callGit("git_fetch", { root, remote: remote || null });
}

export function gitPull(root) {
  return callGit("git_pull", { root });
}

export function gitPush(root, branch = null, setUpstream = false) {
  return callGit("git_push", { root, branch: branch || null, setUpstream: !!setUpstream });
}

export function gitStagePaths(root, paths) {
  return callGit("stage_paths", { root, paths: asArray(paths).map(String) });
}

export function gitUnstagePaths(root, paths) {
  return callGit("unstage_paths", { root, paths: asArray(paths).map(String) });
}

export function gitDiscardPaths(root, paths) {
  return callGit("discard_paths", { root, paths: asArray(paths).map(String) });
}

export function gitCommitStaged(root, message) {
  return callGit("commit_staged", { root, message });
}

export function gitStashPush(root, message = "") {
  return callGit("stash_push", { root, message: message || null });
}

export function gitStashPop(root, ref = null) {
  return callGit("stash_pop", { root, ref: ref || null });
}

export function gitStashDrop(root, ref = null) {
  return callGit("stash_drop", { root, ref: ref || null });
}

export function gitTagCreate(root, name, target = "HEAD") {
  return callGit("tag_create", { root, name, target: target || "HEAD" });
}

export function gitTagDelete(root, name) {
  return callGit("tag_delete", { root, name });
}

export function gitCherryPick(root, hash) {
  return callGit("cherry_pick", { root, hash });
}

export function gitRevert(root, hash) {
  return callGit("revert", { root, hash });
}

export function gitReset(root, hash, mode = "hard") {
  return callGit("git_reset", { root, hash, mode });
}

export function gitMessage(res, fallback) {
  if (typeof res === "string") return res || fallback;
  return res?.message || res?.note || fallback;
}