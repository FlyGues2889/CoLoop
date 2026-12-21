/* 把提交列表排成 VS Code 风格的提交图：每个提交占一行，父提交在下方，分叉自动开新泳道。
   后端提供 parents 时按真实 DAG 画多泳道；只有线性 branch_log 时退化成一条竖向主线。 */

export const GRAPH_ROW_H = 48;
export const GRAPH_LANE_W = 18;
export const GRAPH_PAD_X = 10;
const MAX_LANES = 10;

export function shortHash(hash) {
  const h = String(hash || "");
  return h.length > 8 ? h.slice(0, 8) : h;
}

function laneX(lane) {
  return GRAPH_PAD_X + Math.min(lane, MAX_LANES - 1) * GRAPH_LANE_W;
}

function edgePath(fromLane, toLane, y0, y1) {
  const x0 = laneX(fromLane);
  const x1 = laneX(toLane);
  if (fromLane === toLane) return `M ${x0} ${y0} L ${x1} ${y1}`;
  const dy = y1 - y0;
  return `M ${x0} ${y0} C ${x0} ${y0 + dy * 0.42}, ${x1} ${y1 - dy * 0.42}, ${x1} ${y1}`;
}

export function buildGraph(commits = []) {
  const list = Array.isArray(commits) ? commits : [];
  if (!list.length) return { rows: [], edges: [], nodes: [], width: 28, height: 0, lanes: 0 };

  const anyParents = list.some((c) => Array.isArray(c?.parents) && c.parents.length > 0);
  if (!anyParents) {
    const x = laneX(0);
    const nodes = list.map((c, i) => ({ hash: c.hash, lane: 0, x, y: i * GRAPH_ROW_H + GRAPH_ROW_H / 2, merge: false }));
    const edges = [];
    for (let i = 0; i < list.length - 1; i++) {
      edges.push({ d: edgePath(0, 0, i * GRAPH_ROW_H + GRAPH_ROW_H / 2, (i + 1) * GRAPH_ROW_H + GRAPH_ROW_H / 2), lane: 0 });
    }
    const rows = list.map((c, i) => ({ hash: c.hash, lane: 0, y: i * GRAPH_ROW_H + GRAPH_ROW_H / 2 }));
    return { rows, edges, nodes, width: laneX(0) + GRAPH_PAD_X, height: list.length * GRAPH_ROW_H, lanes: 1 };
  }

  const indexOf = new Map();
  list.forEach((c, i) => indexOf.set(c.hash, i));
  const perRow = [];
  let active = [];
  let maxLanes = 1;
  const seen = new Set();
  const edges = [];
  const nodes = [];
  const rows = [];

  for (let i = 0; i < list.length; i++) {
    const commit = list[i];
    const y = i * GRAPH_ROW_H + GRAPH_ROW_H / 2;
    const yNext = (i + 1) * GRAPH_ROW_H + GRAPH_ROW_H / 2;
    let lane = active.indexOf(commit.hash);
    if (lane === -1) {
      lane = active.findIndex((v) => v == null);
      if (lane === -1) {
        lane = active.length;
        active.push(null);
      }
    }
    const prevActive = active.slice();
    active[lane] = null;

    const parentSet = new Set();
    const parents = (commit.parents || []).filter((p) => {
      if (!p || parentSet.has(p)) return false;
      parentSet.add(p);
      if (seen.has(p)) return false;
      // 指向当前行之后但不在列表里的提交（浅克隆截断）直接忽略
      return indexOf.has(p);
    });

    for (let pi = 0; pi < parents.length; pi++) {
      const p = parents[pi];
      let pl = active.indexOf(p);
      if (pl === -1) {
        if (pi === 0) {
          pl = lane;
          if (active[pl] != null) {
            pl = active.findIndex((v) => v == null);
          }
        } else {
          pl = active.findIndex((v) => v == null);
        }
        if (pl === -1) {
          pl = active.length;
          active.push(null);
        }
        active[pl] = p;
      }
    }
    seen.add(commit.hash);

    let last = active.length - 1;
    while (last >= 0 && active[last] == null) last--;
    const activeAfter = active.slice(0, Math.max(0, last + 1));
    // 继续向下的泳道
    for (let l = 0; l < activeAfter.length; l++) {
      const h = activeAfter[l];
      if (h == null) continue;
      const src = prevActive.indexOf(h);
      const from = src >= 0 ? src : lane;
      edges.push({ d: edgePath(from, l, y, yNext), lane: l, row: i });
      maxLanes = Math.max(maxLanes, from + 1, l + 1);
    }

    rows.push({ hash: commit.hash, lane, y, merge: parents.length > 1 });
    nodes.push({ hash: commit.hash, lane, x: laneX(lane), y, merge: parents.length > 1 });
    perRow.push({ lane, y, merge: parents.length > 1 });
    active = activeAfter;
    maxLanes = Math.max(maxLanes, lane + 1);
  }

  const width = laneX(0) + (maxLanes - 1) * GRAPH_LANE_W + GRAPH_PAD_X;
  return { rows, edges, nodes, width, height: list.length * GRAPH_ROW_H, lanes: maxLanes };
}

export function laneClass(lane) {
  return `lane-${Math.abs(Number(lane) || 0) % 7}`;
}