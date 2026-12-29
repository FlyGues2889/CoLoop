import { ref, computed } from "vue";
import {
  GitUnavailableError,
  gitErrorText,
  gitCommandMissing,
  loadCommitGraph,
  loadCommitDetail,
} from "../../gitRepo.js";

/* 分支视图：提交图、提交详情与页签切换 */
export function useBranchesGraph(S) {
  const {
    proj, sel, currentBranchName, localBranches, isExtended, info,
  } = S;

  const activeTab = ref("overview");
  const graphScope = ref("branch");
  const graphState = ref({ loading: false, error: "", commits: [], extended: false, key: "" });
  const selectedCommit = ref("");
  const commitDetail = ref(null);

  const selTabs = computed(() => {
    const s = sel.value;
    if (!s) return [];
    const tabs = [
      { id: "overview", label: "概览" },
      { id: "graph", label: "提交图" },
    ];
    if (s.kind === "branch" || s.kind === "history") {
      tabs.push({ id: "changes", label: "更改" });
    }
    return tabs;
  });

  function tabHas(id) {
    return selTabs.value.some((t) => t.id === id);
  }

  const graphScopeOptions = computed(() => {
    const s = sel.value;
    if (!s) return [];
    let first = "当前分支";
    if (s.kind === "branch") first = s.ref.current || s.ref.name === currentBranchName.value ? "当前分支" : "此分支";
    else if (s.kind === "history") first = "此分支";
    else first = "此引用";
    return [
      { id: "branch", label: first },
      { id: "all", label: "全部分支" },
    ];
  });

  const graphRev = computed(() => {
    const s = sel.value;
    if (!s) return "";
    if (graphScope.value === "all") return "--all";
    if (s.kind === "branch") return s.ref.name;
    if (s.kind === "history") return s.task.branch || "";
    if (s.kind === "remote" || s.kind === "tag") return s.ref.fullName || s.ref.name;
    return "HEAD";
  });

  const graphFallbackBranches = computed(() => {
    const s = sel.value;
    if (!s) return [];
    if (graphScope.value === "all") return localBranches.value.map((b) => b.name);
    if (s.kind === "branch") return [s.ref.name];
    if (s.kind === "history" && s.task.branch) return [s.task.branch];
    return [];
  });

  const graphKey = computed(() => (sel.value ? `${sel.value.key}|${graphScope.value}` : ""));

  const graphError = computed(() => {
    if (graphState.value.error) return graphState.value.error;
    const s = sel.value;
    if (!isExtended.value && s && (s.kind === "remote" || s.kind === "tag")) {
      return "基础模式不支持远端分支与标签的提交图";
    }
    return "";
  });

  function fallbackFilesForCommit(hash) {
    const out = [];
    const seen = new Set();
    const h = String(hash || "");
    if (!h) return out;
    for (const sec of info.value?.sectors || []) {
      for (const c of sec.commits || []) {
        const ch = String(c?.hash || "");
        if (!ch || !(ch === h || ch.startsWith(h) || h.startsWith(ch))) continue;
        for (const f of c.files || []) {
          const path = typeof f === "string" ? f : String(f?.path || f?.file || f?.name || "");
          if (!path || seen.has(path)) continue;
          seen.add(path);
          out.push({
            path,
            oldPath: typeof f === "object" ? String(f?.old_path || f?.oldPath || "") : "",
            status: typeof f === "object" ? String(f?.status || f?.code || "") : "",
            additions: typeof f === "object" ? f?.additions ?? null : null,
            deletions: typeof f === "object" ? f?.deletions ?? null : null,
            sector: sec.name || sec.id || "",
            diff: "",
          });
        }
      }
    }
    return out;
  }

  function detailBase(hash) {
    const commits = graphState.value.commits || [];
    const c = commits.find((x) => x.hash === hash) || commits.find((x) => x.hash.startsWith(hash) || hash.startsWith(x.hash)) || null;
    if (c) {
      return {
        hash: c.hash,
        subject: c.subject || "",
        message: c.message || c.subject || "",
        author: c.author || "",
        time: c.time || 0,
        parents: c.parents || [],
        refs: c.refs || [],
      };
    }
    return { hash, subject: "", message: "", author: "", time: 0, parents: [], refs: [] };
  }

  function fallbackDetail(hash, base) {
    const files = fallbackFilesForCommit(hash);
    return {
      ...base,
      files,
      file: "",
      diff: "",
      stats: null,
      loading: false,
      fileLoading: false,
      extended: false,
      error: "",
      noFilesNote: files.length ? "" : "暂无文件列表",
    };
  }

  async function loadDetail(hash, file = "") {
    if (!hash) {
      S.flags.detailSeq++;
      commitDetail.value = null;
      return;
    }
    const seq = ++S.flags.detailSeq;
    const base = detailBase(hash);
    const prev = commitDetail.value;
    const sameHash = !!(prev && prev.hash === hash && !prev.loading);
    const canExtended = isExtended.value && !gitCommandMissing("commit_detail");
    if (canExtended) {
      commitDetail.value = file && sameHash
        ? { ...prev, file, fileLoading: true }
        : { ...base, loading: true, extended: true, files: [], file: file || "", diff: "", stats: null };
      try {
        const d = await loadCommitDetail(proj.root, hash, file);
        if (seq !== S.flags.detailSeq) return;
        const prevFiles = sameHash && prev?.files?.length ? prev.files : [];
        commitDetail.value = {
          ...base,
          ...d,
          files: d.files && d.files.length ? d.files : prevFiles,
          file: file || d.file || "",
          diff: d.diff || "",
          stats: d.stats || null,
          loading: false,
          fileLoading: false,
          extended: true,
          error: "",
        };
      } catch (e) {
        if (seq !== S.flags.detailSeq) return;
        if (e instanceof GitUnavailableError) {
          commitDetail.value = fallbackDetail(hash, base);
          return;
        }
        commitDetail.value = {
          ...base,
          loading: false,
          fileLoading: false,
          extended: true,
          files: [],
          file: "",
          diff: "",
          stats: null,
          error: gitErrorText(e, "读取提交详情失败"),
        };
      }
      return;
    }
    commitDetail.value = fallbackDetail(hash, base);
  }

  async function loadGraph({ force = false } = {}) {
    const s = sel.value;
    const seq = ++S.flags.graphSeq;
    if (!s || !proj.root) {
      graphState.value = { loading: false, error: "", commits: [], extended: false, key: "" };
      selectedCommit.value = "";
      S.flags.detailSeq++;
      commitDetail.value = null;
      return;
    }
    const key = graphKey.value;
    const keep = graphState.value.key === key && !force;
    graphState.value = {
      loading: true,
      error: "",
      commits: keep ? graphState.value.commits : [],
      extended: keep ? graphState.value.extended : false,
      key,
    };
    let res;
    try {
      res = await loadCommitGraph(proj.root, graphRev.value, {
        limit: 80,
        fallbackBranches: graphFallbackBranches.value,
        tryExtended: isExtended.value,
      });
    } catch (e) {
      res = { extended: false, commits: [], error: gitErrorText(e, "读取提交图失败") };
    }
    if (seq !== S.flags.graphSeq) return;
    const commits = res.commits || [];
    graphState.value = { loading: false, error: res.error || "", commits, extended: !!res.extended, key };
    if (!commits.length) {
      selectedCommit.value = "";
      S.flags.detailSeq++;
      commitDetail.value = null;
      return;
    }
    let want = commits.some((c) => c.hash === selectedCommit.value) ? selectedCommit.value : "";
    if (!want) {
      const target = s.kind === "branch" ? s.ref.name : s.kind === "history" ? s.task.branch : "";
      const hit = target ? commits.find((c) => (c.refs || []).includes(target)) : null;
      want = hit?.hash || commits[0].hash;
    }
    selectedCommit.value = want;
    await loadDetail(want);
  }

  function selectCommit(hash) {
    if (!hash) return;
    if (hash === selectedCommit.value && commitDetail.value && !commitDetail.value.error && !commitDetail.value.loading) return;
    selectedCommit.value = hash;
    loadDetail(hash);
  }

  function pickCommitFile(path) {
    const d = commitDetail.value;
    if (!d || !path || !d.extended) return;
    if (d.file === path && !d.fileLoading) return;
    loadDetail(d.hash, path);
  }

  function onGraphScopeChange(val) {
    const next = val === "all" ? "all" : "branch";
    if (next === graphScope.value) return;
    graphScope.value = next;
    selectedCommit.value = "";
    S.flags.detailSeq++;
    commitDetail.value = null;
    loadGraph();
  }

  function setTab(id) {
    if (!id || activeTab.value === id) return;
    activeTab.value = id;
    S.selectedChange.value = null;
    if (id === "graph" && sel.value) {
      if (graphState.value.key !== graphKey.value) loadGraph();
      else if (!graphState.value.loading && graphState.value.error) loadGraph({ force: true });
    }
  }

  function onTabsChange(e) {
    const t = e?.target?.selectedTab;
    const f = t?.getAttribute?.("for") || "";
    const prefix = "br-tab-";
    if (f.startsWith(prefix)) setTab(f.slice(prefix.length));
  }

  return {
    activeTab, graphScope, graphState, selectedCommit, commitDetail,
    selTabs, tabHas, graphScopeOptions, graphRev, graphFallbackBranches, graphKey, graphError,
    fallbackFilesForCommit, detailBase, fallbackDetail, loadDetail, loadGraph,
    selectCommit, pickCommitFile, onGraphScopeChange, setTab, onTabsChange,
  };
}
