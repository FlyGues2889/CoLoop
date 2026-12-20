/* 板块布局：与地图页一致——先排文件夹（分组），再排文件（独立板块），同类按字母顺序 */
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

/* 板块显示名：根目录、以及容器里「和子文件夹同级」的文件都显示为 .\，
   不再叫「直属」；旧缓存里这类板块的 name 还是容器名，也能正确显示 */
export function sectorLabel(sector, sectors) {
  if (!sector) return "";
  if (sector.dir === "." || sector.name === ".\\") return ".\\";
  const dir = sector.dir || "";
  if (!dir.includes("/")) {
    const members = (sectors || []).filter(
      (x) => x.dir === dir || (x.dir || "").startsWith(dir + "/")
    );
    if (members.length > 1 && members.some((x) => x.dir !== dir)) return ".\\";
  }
  return sector.name;
}

export function sectorDisplayName(sectors, id) {
  const list = sectors || [];
  return sectorLabel(list.find((s) => s.id === id), list) || id;
}

export function buildSectorBlocks(sectors) {
  const gmap = new Map();
  for (const s of sectors || []) {
    const dir = s.dir === "." ? "root" : s.dir;
    const parts = dir === "root" ? [] : dir.split("/");
    const key = parts.length > 1 ? parts[0] : dir;
    const gname = dir === "root" ? ".\\" : parts.length > 1 ? parts[0] : s.name;
    if (!gmap.has(key)) gmap.set(key, { key, name: gname, sectors: [] });
    gmap.get(key).sectors.push(s);
  }

  const groups = [...gmap.values()].map((g) => {
    const kids = g.sectors
      .slice()
      .sort((a, b) => {
        // 组内先排文件夹（子目录板块），再排文件（容器直属文件），同类按字母顺序
        const al = a.dir === g.key ? 1 : 0;
        const bl = b.dir === g.key ? 1 : 0;
        return al - bl || cmpName(a.dir, b.dir);
      })
      .map((s) => ({
        s,
        label: sectorLabel(s, sectors),
      }));
    return { ...g, kids, single: g.sectors.length === 1 };
  });

  // 文件夹文件夹（多板块分组）在前，独立板块（文件）在后，各自按字母顺序
  groups.sort((a, b) => {
    const af = a.single ? 1 : 0;
    const bf = b.single ? 1 : 0;
    if (af !== bf) return af - bf;
    const an = a.single ? a.kids[0].label : a.name;
    const bn = b.single ? b.kids[0].label : b.name;
    return cmpName(an, bn);
  });

  const tinted = groups.map((g, gi) => ({
    ...g,
    tint: GROUP_TINTS[gi % GROUP_TINTS.length],
  }));

  const blocks = [];
  const singles = [];
  for (const g of tinted) {
    if (g.single) {
      singles.push(g.kids[0]);
    } else {
      blocks.push({ type: "group", key: g.key, name: g.name, tint: g.tint, kids: g.kids });
    }
  }
  if (singles.length) blocks.push({ type: "singles", kids: singles });
  return blocks;
}