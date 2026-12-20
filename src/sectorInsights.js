/* 板块地图的派生逻辑：关注筛选、健康标记、关联、快照对比、导出 */

export const STALE_SECS = 14 * 86400;

export const FOCUS_FILTERS = [
  { id: "running", label: "执行中", icon: "progress_activity" },
  { id: "review", label: "待审查", icon: "rate_review" },
  { id: "dirty", label: "有未提交", icon: "edit_note" },
  { id: "conflict", label: "有冲突", icon: "merge_type" },
  { id: "gate_failed", label: "门禁失败", icon: "gpp_bad" },
  { id: "stale", label: "久未触碰", icon: "ac_unit" },
];

export function taskSectorIds(t) {
  if (!t) return [];
  if (Array.isArray(t.sectors) && t.sectors.length) return t.sectors;
  return t.sector ? [t.sector] : [];
}

export function relInDir(file, dir) {
  const f = String(file || "").replace(/\\/g, "/").replace(/^\.\//, "");
  if (!f) return false;
  if (dir === ".") return !f.includes("/");
  return f === dir || f.startsWith(dir + "/");
}

export function sectorDirs(s) {
  if (!s) return [];
  if (Array.isArray(s.dirs) && s.dirs.length) return s.dirs;
  return s.dir ? [s.dir] : [];
}

export function fileInSector(file, s) {
  return sectorDirs(s).some((d) => relInDir(file, d));
}

/* 单个板块的健康 / 关注标记；tasks 为经手该板块的任务列表 */
export function sectorFlags(s, list, nowMs) {
  const tasks = list || [];
  const active = tasks.filter((t) => !t.archived);
  const has = (fn) => active.some(fn);
  const running = has((t) => t.status === "running");
  const review = has((t) => t.status === "review");
  const conflict = has((t) => (t.merge_state?.conflicts || []).length > 0);
  const gateFailed = has((t) => t.gate_result && t.gate_result.passed === false);
  const dirty = (s.dirty || []).length > 0;
  const touched = Number(s.last_touched || 0) * 1000;
  const busyTask = tasks.some((t) => ["running", "review", "awaiting_approval"].includes(t.status));
  const stale = s.files > 0 && !busyTask && (!touched || nowMs - touched > STALE_SECS * 1000);
  const recent = touched > 0 && nowMs - touched < 24 * 3600 * 1000;
  return { running, review, dirty, conflict, gate_failed: gateFailed, stale, recent };
}

export function matchesFocus(flags, selected) {
  if (!selected || !selected.length) return true;
  return selected.some((id) => !!flags[id]);
}

/* 关联表：板块 id → [{ other, count, last, refs }] */
export function buildRelations(couplings, refPairs) {
  const map = {};
  const add = (a, b, count, last, refs) => {
    if (!a || !b || a === b) return;
    if (!map[a]) map[a] = new Map();
    const cur = map[a].get(b) || { other: b, count: 0, last: 0, refs: 0 };
    cur.count += count;
    cur.refs += refs;
    cur.last = Math.max(cur.last, last || 0);
    map[a].set(b, cur);
  };
  for (const c of couplings || []) {
    add(c.a, c.b, c.count || 0, c.last, 0);
    add(c.b, c.a, c.count || 0, c.last, 0);
  }
  for (const [a, b] of refPairs || []) {
    add(a, b, 0, 0, 1);
    add(b, a, 0, 0, 1);
  }
  const out = {};
  for (const [k, m] of Object.entries(map)) {
    out[k] = [...m.values()].sort((x, y) => y.count - x.count || y.refs - x.refs);
  }
  return out;
}

/* 任务 refs 依赖 → 板块对（去重计数） */
export function refPairsOf(tasks, sectors) {
  const byId = {};
  for (const t of tasks || []) byId[t.id] = t;
  const pairs = new Map();
  const idsOf = (t) => {
    const set = new Set(taskSectorIds(t));
    for (const f of t.changed_files || []) {
      for (const s of sectors || []) if (fileInSector(f, s)) set.add(s.id);
    }
    return [...set];
  };
  for (const t of tasks || []) {
    const a = idsOf(t);
    for (const rid of t.refs || []) {
      const r = byId[rid];
      if (!r) continue;
      const b = idsOf(r);
      for (const x of a) for (const y of b) {
        if (x === y) continue;
        const key = x < y ? `${x}|${y}` : `${y}|${x}`;
        pairs.set(key, (pairs.get(key) || 0) + 1);
      }
    }
  }
  const out = [];
  for (const key of pairs.keys()) {
    const [a, b] = key.split("|");
    out.push([a, b]);
  }
  return out;
}

/* 活跃度热度：0 冷 → 1 热；按板块里最大活跃度归一 */
export function heatOf(s, maxActive) {
  const v = (s.commits7 || 0) * 2 + (s.commits30 || 0);
  if (!maxActive || !v) return 0;
  return Math.min(1, v / maxActive);
}

/* 热度色层：统一用 tertiary，只改透明度，越活跃越不透明 */
export const HEAT_ALPHA_MIN = 0.1;
export const HEAT_ALPHA_MAX = 0.35;

export function heatOpacity(t) {
  const k = Math.max(0, Math.min(1, Number(t) || 0));
  return HEAT_ALPHA_MIN + (HEAT_ALPHA_MAX - HEAT_ALPHA_MIN) * k;
}

export function heatColor(t) {
  return `color-mix(in srgb, var(--tertiary) ${Math.round(heatOpacity(t) * 100)}%, transparent)`;
}

export const WIDTH_MODES = [
  { id: "files", label: "文件数", icon: "description" },
  { id: "bytes", label: "字节", icon: "data_usage" },
  { id: "activity", label: "活跃度", icon: "local_fire_department" },
];

export function cardWidth(s, mode, maxima) {
  const m = maxima || {};
  const min = 128;
  const span = 72;
  if (mode === "bytes") {
    const r = m.bytes ? Math.sqrt((s.bytes || 0) / m.bytes) : 0;
    return Math.round(min + Math.min(1, r) * span);
  }
  if (mode === "activity") {
    const v = (s.commits7 || 0) * 2 + (s.commits30 || 0);
    const r = m.activity ? v / m.activity : 0;
    return Math.round(min + Math.min(1, r) * span);
  }
  const r = m.files ? Math.sqrt((s.files || 0) / m.files) : 0;
  return Math.round(min + Math.min(1, r) * span);
}

function shortSize(b) {
  if (!b) return "0 B";
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1024 / 1024).toFixed(1)} MB`;
}

/* 快照对比：新增 / 删除 / 改名 / 体积变化 / 首次被某 AI 经手 */
export function snapshotDiff(prev, latest) {
  const p = prev?.sectors || [];
  const l = latest?.sectors || [];
  const pm = new Map(p.map((s) => [s.id, s]));
  const lm = new Map(l.map((s) => [s.id, s]));
  const added = l.filter((s) => !pm.has(s.id));
  const removed = p.filter((s) => !lm.has(s.id));
  const renamed = [];
  for (const s of l) {
    const old = pm.get(s.id);
    if (old && old.name !== s.name) renamed.push({ id: s.id, from: old.name, to: s.name, dir: s.dir });
  }
  // 同目录不同 id 视为改名/合并
  const usedRemoved = new Set();
  for (const s of added) {
    const old = removed.find((x) => !usedRemoved.has(x.id) && x.dir === s.dir);
    if (old) {
      usedRemoved.add(old.id);
      renamed.push({ id: s.id, from: old.name, to: s.name, dir: s.dir });
    }
  }
  const addedIds = new Set(added.map((s) => s.id));
  const removedIds = new Set([...removed.map((s) => s.id), ...usedRemoved]);
  const changed = [];
  for (const s of l) {
    const old = pm.get(s.id);
    if (!old || addedIds.has(s.id)) continue;
    if (old.bytes !== s.bytes || old.files !== s.files) {
      const delta = s.bytes - old.bytes;
      changed.push({
        id: s.id,
        name: s.name,
        before: old.bytes,
        after: s.bytes,
        filesDelta: s.files - old.files,
        pct: old.bytes > 0 ? Math.round((delta / old.bytes) * 100) : 0,
      });
    }
  }
  changed.sort((a, b) => Math.abs(b.after - b.before) - Math.abs(a.after - a.before));
  const firstAi = [];
  for (const s of l) {
    const old = pm.get(s.id);
    const nowAgents = s.agents || [];
    const beforeAgents = old?.agents || [];
    if (nowAgents.length && beforeAgents.length === 0) {
      firstAi.push({ id: s.id, name: s.name, agents: nowAgents });
    }
  }
  return { added: added.filter((s) => !removedIds.has(s.id)), removed: removed.filter((s) => !usedRemoved.has(s.id)), renamed, changed, firstAi };
}

function escXml(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

/* 地图 Markdown：可直接贴进 README */
export function exportMarkdown(info, extra = {}) {
  const sectors = (info?.sectors || []).filter((s) => s.dir !== ".");
  const lines = [];
  lines.push(`# ${info?.name || "项目"} 板块地图`);
  lines.push("");
  lines.push(
    `> ${info?.branch || "无分支"} · ${info?.total_files || 0} 文件 · ${shortSize(info?.total_bytes || 0)} · 由 CoLoop 生成`
  );
  lines.push("");
  lines.push("| 板块 | 路径 | 文件 | 体积 | 近 7 天提交 | 职责 | 约定 |");
  lines.push("| --- | --- | ---: | ---: | ---: | --- | ---: |");
  const kb = extra.knowledge || {};
  for (const s of sectors) {
    const dirs = sectorDirs(s)
      .map((d) => (d === "." ? ".\\" : d))
      .join("、");
    const duty = (s.desc || "").replace(/\|/g, "\\|").replace(/\n/g, " ");
    lines.push(
      `| ${s.name} | ${dirs} | ${s.files || 0} | ${shortSize(s.bytes)} | ${s.commits7 || 0} | ${duty || "—"} | ${kb[s.id] || 0} |`
    );
  }
  const cs = (info?.couplings || []).slice(0, 10);
  if (cs.length) {
    lines.push("");
    lines.push("## 常一起改的板块");
    lines.push("");
    for (const c of cs) lines.push(`- ${c.a} ↔ ${c.b}：${c.count} 次`);
  }
  return lines.join("\n") + "\n";
}

/* 简化 SVG 地图：分组色块 + 板块卡片，可贴进 README */
export function exportSvg(info) {
  const sectors = (info?.sectors || []).filter((s) => s.dir !== ".");
  const W = 960;
  const pad = 20;
  const cardW = 200;
  const cardH = 64;
  const gap = 10;
  const cols = Math.floor((W - pad * 2 - 20) / (cardW + gap)) || 1;
  const groups = new Map();
  for (const s of sectors) {
    const parts = (s.dir || "").split("/");
    const key = parts.length > 1 ? parts[0] : s.dir;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(s);
  }
  const blocks = [];
  let y = 64;
  for (const [gname, list] of groups) {
    const rows = Math.ceil(list.length / cols);
    const h = 30 + rows * (cardH + gap);
    blocks.push({ gname, list, y, h });
    y += h + 14;
  }
  const H = y + pad;
  let out = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" font-family="system-ui, -apple-system, 'Segoe UI', sans-serif">`;
  out += `<rect width="${W}" height="${H}" rx="16" fill="#f6f7f9"/>`;
  out += `<text x="${pad}" y="36" font-size="20" font-weight="600" fill="#1b1c1e">${escXml(info?.name || "项目")}</text>`;
  out += `<text x="${W - pad}" y="36" font-size="12" text-anchor="end" fill="#5c5f66">${sectors.length} 板块 · ${info?.total_files || 0} 文件</text>`;
  for (const b of blocks) {
    out += `<rect x="${pad}" y="${b.y}" width="${W - pad * 2}" height="${b.h}" rx="16" fill="#e9ebef"/>`;
    out += `<text x="${pad + 14}" y="${b.y + 20}" font-size="12" font-weight="600" fill="#4a4e55">${escXml(b.gname)}</text>`;
    b.list.forEach((s, i) => {
      const cx = pad + 14 + (i % cols) * (cardW + gap);
      const cy = b.y + 30 + Math.floor(i / cols) * (cardH + gap);
      out += `<rect x="${cx}" y="${cy}" width="${cardW}" height="${cardH}" rx="12" fill="#ffffff"/>`;
      const name = s.name.length > 16 ? s.name.slice(0, 15) + "…" : s.name;
      out += `<text x="${cx + 12}" y="${cy + 24}" font-size="13" font-weight="600" fill="#1b1c1e">${escXml(name)}</text>`;
      out += `<text x="${cx + 12}" y="${cy + 44}" font-size="11" fill="#5c5f66">${s.files || 0} 文件 · ${escXml(shortSize(s.bytes))}</text>`;
    });
  }
  out += "</svg>";
  return out;
}

/* 时间线合并：任务 / 提交 / 知识条目按时间倒序 */
export function sectorTimeline({ tasks, sector, knowledge }) {
  const items = [];
  for (const t of tasks || []) {
    const ts = t.ended_at || t.updated_at || t.created_at || 0;
    if (ts) items.push({ kind: "task", ts, task: t });
  }
  for (const c of sector?.commits || []) {
    items.push({ kind: "commit", ts: c.time || 0, commit: c });
  }
  for (const k of knowledge || []) {
    if (k.created_at) items.push({ kind: "knowledge", ts: k.created_at, item: k });
  }
  items.sort((a, b) => b.ts - a.ts);
  return items;
}

export function liveStageText(ev, last) {
  if (ev?.kind === "permission_request") return "等待权限确认";
  switch (last) {
    case "tool_call":
    case "tool_call_update":
      return "调用工具";
    case "agent_message":
      return "正在回复";
    case "agent_thought":
      return "思考中";
    case "usage":
      return "执行中";
    default:
      return "等待 Agent 响应";
  }
}