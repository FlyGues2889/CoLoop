/* 板块布局：与地图页一致的字母序分组、文件夹包裹与独立板块并行排布 */
export const GROUP_TINTS = [
  "var(--grp-1)",
  "var(--grp-2)",
  "var(--grp-3)",
  "var(--grp-4)",
  "var(--grp-5)",
  "var(--grp-6)",
  "var(--grp-7)",
];

function cmpName(a, b) {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
}

export function buildSectorBlocks(sectors) {
  const gmap = new Map();
  for (const s of sectors || []) {
    const dir = s.dir === "." ? "root" : s.dir;
    const parts = dir === "root" ? [] : dir.split("/");
    const key = parts.length > 1 ? parts[0] : dir;
    const gname = parts.length > 1 ? parts[0] : s.name;
    if (!gmap.has(key)) gmap.set(key, { key, name: gname, sectors: [] });
    gmap.get(key).sectors.push(s);
  }

  const groups = [...gmap.values()].map((g) => {
    const kids = g.sectors
      .slice()
      .sort((a, b) => {
        const al = a.dir === g.key ? 1 : 0;
        const bl = b.dir === g.key ? 1 : 0;
        return al - bl || cmpName(a.dir, b.dir);
      })
      .map((s) => ({
        s,
        label: s.name === g.name && g.sectors.length > 1 ? "直属" : s.name,
      }));
    return { ...g, kids, single: g.sectors.length === 1 };
  });

  groups.sort((a, b) => {
    if (a.key === "root") return 1;
    if (b.key === "root") return -1;
    return cmpName(a.name, b.name);
  });

  const tinted = groups.map((g, gi) => ({
    ...g,
    tint: GROUP_TINTS[gi % GROUP_TINTS.length],
  }));

  const blocks = [];
  let pend = [];
  const flush = () => {
    if (pend.length) {
      blocks.push({ type: "singles", kids: pend });
      pend = [];
    }
  };
  for (const g of tinted) {
    if (g.single) {
      pend.push(g.kids[0]);
    } else {
      flush();
      blocks.push({ type: "group", key: g.key, name: g.name, tint: g.tint, kids: g.kids });
    }
  }
  flush();
  return blocks;
}
