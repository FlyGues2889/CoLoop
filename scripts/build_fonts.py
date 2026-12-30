# -*- coding: utf-8 -*-
"""
build_fonts.py —— CoLoop 本地字体资源瘦身与重新生成脚本

职责：
1. 扫描 src/**/*.{vue,js,ts} 与 index.html，收集实际用到的 Material Symbols 图标名；
2. Maple Mono（等宽）：仅保留拉丁与常用代码符号，子集化为 WOFF2（中文不再由等宽字体提供）；
3. HarmonyOS Sans SC：保留完整 CJK 覆盖，仅由 TTF 重压缩为 WOFF2；
4. Material Symbols Rounded：按收集到的图标名子集化（保留可变轴 fvar/gvar 与 ligature 规则）；
5. 自检产物：图标 glyph 存在、有轮廓、ligature 规则保留，输出体积与覆盖清单。

用法（任意装有 Python 3 的环境）：
    python scripts\build_fonts.py              # 重新生成全部瘦身后字体
    python scripts\build_fonts.py --check-only # 只自检现有产物，不重新生成

依赖：fontTools 4.63.0；WOFF2 压缩由 fontTools 自动使用 brotlicffi。

注意：重新生成 Maple / HarmonyOS 需要原始 TTF。瘦身完成后旧 TTF 已被删除，
如需重建这两组字体，请先从 git 历史恢复对应 TTF 到 src/assets/fonts/ 再运行本脚本；
Material Symbols 源字体来自 node_modules，仅在安装依赖后可用。
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

# ---------------------------------------------------------------------------
# 路径与常量
# ---------------------------------------------------------------------------

ROOT = Path(__file__).resolve().parent.parent
FONTS_DIR = ROOT / "src" / "assets" / "fonts"
SRC_DIR = ROOT / "src"
INDEX_HTML = ROOT / "index.html"

MS_SOURCE = ROOT / "node_modules" / "material-symbols" / "material-symbols-rounded.woff2"
ICON_LIST_FILE = ROOT / "scripts" / "font-icons.json"

# Maple Mono 保留的字符区间（拉丁 + 代码常用符号；CJK 全部交由回退链的 HarmonyOS Sans SC）
MAPLE_UNICODES = [
    "U+0020-007F",   # Basic Latin（可打印 ASCII）
    "U+00A0-00FF",   # Latin-1 Supplement
    "U+0100-017F",   # Latin Extended-A
    "U+2010-202F",   # 常用标点（连字符、引号、省略号等）
    "U+2030-203F",   # 分号、撇号类补充
    "U+2070-209F",   # 上标下标、类字母符号
    "U+20A0-20AF",   # 货币符号
    "U+2100-214F",   # 类字母符号
    "U+2190-21FF",   # 箭头
    "U+2200-22FF",   # 数学运算符
    "U+2300-23FF",   # 杂项技术符号
    "U+2500-257F",   # Box Drawing（diff / 树形 / 边框）
    "U+2580-259F",   # Block Elements（色块）
    "U+25A0-25FF",   # Geometric Shapes
    "U+2600-26FF",   # 杂项符号
]

# Maple：项目内未对代码文本应用斜体（全 src 无 font-style: italic/oblique 作用于等宽元素），
# 因此只保留 Regular / Bold 两个正字重，Italic 与 BoldItalic 不参与打包。
MAPLE_FACES = [
    {
        "src": "MapleMono-NF-CN-Regular.ttf",
        "out": "MapleMono-Regular.woff2",
        "weight": "400",
    },
    {
        "src": "MapleMono-NF-CN-Bold.ttf",
        "out": "MapleMono-Bold.woff2",
        "weight": "700",
    },
]

HARMONY_FACES = [
    {"src": "HarmonyOS_Sans_SC_Regular.ttf", "out": "HarmonyOS_Sans_SC_Regular.woff2"},
    {"src": "HarmonyOS_Sans_SC_Medium.ttf", "out": "HarmonyOS_Sans_SC_Medium.woff2"},
]

# 图标名候选 token：小写下划线式命名（Material Symbols 名称规则）
TOKEN_RE = re.compile(r"[a-z][a-z0-9_]+")
# 模板里直接写在图标 span 内的文本：<span class="material-symbols-rounded[-fill]">...</span>
SPAN_RE = re.compile(
    r"<span[^>]*material-symbols-rounded(?:-fill)?[^>]*>(.*?)</span>", re.S
)
# 模板属性 icon="名称"
ATTR_ICON_RE = re.compile(r'\bicon\s*=\s*"([a-z][a-z0-9_]+)"')
# JS/TS 数据表里的 icon: "名称"
ICON_PROP_RE = re.compile(r"icon:\s*[\"`]([^\"`]+)[\"`]|icon:\s*'([^']+)'")
# 普通字符串字面量（安全网：兜底收集动态映射里的图标名；三类引号各自配对，避免跨行吞配）
QUOTED_RE = re.compile(r'"([^"]+)"|\'([^\']+)\'|`([^`]+)`')

SCAN_EXTS = {".vue", ".js", ".ts", ".html"}
SCAN_SKIP_DIRS = {"vendor"}


# ---------------------------------------------------------------------------
# 图标收集
# ---------------------------------------------------------------------------


def _iter_source_files() -> list[Path]:
    files: list[Path] = []
    for path in SRC_DIR.rglob("*"):
        if not path.is_file():
            continue
        if path.suffix not in SCAN_EXTS:
            continue
        if any(part in SCAN_SKIP_DIRS for part in path.relative_to(SRC_DIR).parts):
            continue
        files.append(path)
    if INDEX_HTML.exists():
        files.append(INDEX_HTML)
    return files


def collect_icon_names() -> tuple[set[str], set[str], set[str]]:
    """返回 (收集到的图标名集合, 源字体里不存在的候选名集合, 带 .fill 变体的图标集合)。

    收集三路来源求并集：
      1. 模板图标 span 的直写文本；
      2. 模板图标 span 插值里的字符串字面量；
      3. JS/TS 中 `icon: "名称"` 与全部字符串字面量（安全网，覆盖动态映射）。
    最后与源字体真实存在的 ligature 图标名求交集，过滤掉普通英文单词。
    """
    explicit: set[str] = set()
    quoted: set[str] = set()

    for path in _iter_source_files():
        text = path.read_text(encoding="utf-8")

        for span in SPAN_RE.finditer(text):
            body = span.group(1).strip()
            if not body:
                continue
            if "{{" in body:
                for m in QUOTED_RE.finditer(body):
                    name = next(g for g in m.groups() if g is not None)
                    if TOKEN_RE.fullmatch(name.strip()):
                        explicit.add(name.strip())
            elif TOKEN_RE.fullmatch(body):
                explicit.add(body)

        for m in ATTR_ICON_RE.finditer(text):
            explicit.add(m.group(1).strip())

        for m in ICON_PROP_RE.finditer(text):
            name = next(g for g in m.groups() if g is not None)
            if TOKEN_RE.fullmatch(name.strip()):
                explicit.add(name.strip())

        for m in QUOTED_RE.finditer(text):
            name = next(g for g in m.groups() if g is not None)
            name = name.strip()
            if TOKEN_RE.fullmatch(name):
                quoted.add(name)

    # 项目级板块配置里的自定义图标（如 .project-os/sectors.json 的 icon 字段）不在 src 扫描范围内
    sectors_file = ROOT / ".project-os" / "sectors.json"
    if sectors_file.exists():
        try:
            sectors_data = json.loads(sectors_file.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            sectors_data = None

        def _collect_config_icons(node) -> None:
            if isinstance(node, dict):
                for key, value in node.items():
                    if key == "icon" and isinstance(value, str) and TOKEN_RE.fullmatch(value.strip()):
                        explicit.add(value.strip())
                    _collect_config_icons(value)
            elif isinstance(node, list):
                for item in node:
                    _collect_config_icons(item)

        _collect_config_icons(sectors_data)

    from fontTools.ttLib import TTFont

    with TTFont(str(MS_SOURCE)) as font:
        valid: set[str] = set()
        has_fill: set[str] = set()
        for glyph in font.getGlyphOrder():
            if glyph == ".notdef":
                continue
            if glyph.endswith(".fill"):
                has_fill.add(glyph[:-5])
            else:
                valid.add(glyph)

    collected = {name for name in (explicit | quoted) if name in valid}
    missing = {name for name in (explicit | quoted) if name not in valid}
    # 记录哪些图标在源字体里带有 .fill 变体
    collected_with_fill = {name for name in collected if name in has_fill}
    return collected, missing, collected_with_fill


# ---------------------------------------------------------------------------
# 子集化调用
# ---------------------------------------------------------------------------


def _run_subset(args: list[str]) -> None:
    """调用 fontTools.subset（优先同目录 pyftsubset，退回 python -m fontTools.subset）。"""
    pyftsubset = Path(sys.executable).parent / "Scripts" / "pyftsubset.exe"
    if pyftsubset.exists():
        cmd = [str(pyftsubset)]
    else:
        cmd = [sys.executable, "-m", "fontTools.subset"]
    cmd.extend(args)
    result = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    if result.returncode != 0:
        sys.stderr.write(result.stdout + "\n" + result.stderr + "\n")
    result.check_returncode()


def subset_maple() -> list[tuple[str, int, int]]:
    """Maple Mono 拉丁子集化，返回 (输出文件名, 源字节, 产物字节)。"""
    report: list[tuple[str, int, int]] = []
    for face in MAPLE_FACES:
        src = FONTS_DIR / face["src"]
        out = FONTS_DIR / face["out"]
        src_size = src.stat().st_size if src.exists() else -1
        args = [
            str(src),
            f"--output-file={out}",
            "--flavor=woff2",
            f"--unicodes={','.join(MAPLE_UNICODES)}",
            "--layout-features=*",
        ]
        _run_subset(args)
        report.append((face["out"], src_size, out.stat().st_size))
    return report


def recompress_harmony() -> list[tuple[str, int, int]]:
    """HarmonyOS Sans SC 全量转 WOFF2（不裁汉字）。"""
    report: list[tuple[str, int, int]] = []
    for face in HARMONY_FACES:
        src = FONTS_DIR / face["src"]
        out = FONTS_DIR / face["out"]
        src_size = src.stat().st_size if src.exists() else -1
        args = [
            str(src),
            f"--output-file={out}",
            "--flavor=woff2",
            "--unicodes=*",
            "--layout-features=*",
        ]
        _run_subset(args)
        report.append((face["out"], src_size, out.stat().st_size))
    return report


def subset_material_symbols(icons: set[str], fills: set[str]) -> tuple[Path, int, int, int]:
    """Material Symbols 子集化，返回 (产物路径, 源字节, 产物字节, 图标数)。"""
    out = FONTS_DIR / "MaterialSymbolsRounded-subset.woff2"
    glyphs = sorted(icons) + [f"{name}.fill" for name in sorted(fills)]
    # 保留 ligature 所需的 ASCII 组件字符
    text = "abcdefghijklmnopqrstuvwxyz0123456789_ "
    args = [
        str(MS_SOURCE),
        f"--output-file={out}",
        "--flavor=woff2",
        f"--text={text}",
        f"--glyphs={','.join(glyphs)}",
        "--layout-features=*",
        "--glyph-names",
        # 关闭布局闭包：只保留显式列出的图标与 ligature 组件字符，避免按公共字母连带收整包
        "--no-layout-closure",
    ]
    _run_subset(args)
    return out, MS_SOURCE.stat().st_size, out.stat().st_size, len(icons)


# ---------------------------------------------------------------------------
# 自检
# ---------------------------------------------------------------------------


def _glyph_has_outline(font, glyph_name: str) -> bool:
    glyf = font["glyf"]
    glyph = glyf[glyph_name]
    if glyph.numberOfContours != 0:
        return True  # 含轮廓或复合轮廓
    return False


def _liga_outputs(font) -> set[str]:
    """收集 GSUB rlig/liga 规则输出的图标 glyph 名集合。"""
    outputs: set[str] = set()
    gsub = font["GSUB"].table
    for lookup in gsub.LookupList.Lookup:
        for sub in lookup.SubTable:
            if hasattr(sub, "ExtSubTable"):
                sub = sub.ExtSubTable
            if not hasattr(sub, "ligatures"):
                continue
            for _first, ligs in sub.ligatures.items():
                for lig in ligs:
                    outputs.add(lig.LigGlyph)
    return outputs


def check_material_symbols(icons: set[str], fills: set[str]) -> list[str]:
    """自检产物图标覆盖，返回告警列表（空列表即全部通过）。"""
    out = FONTS_DIR / "MaterialSymbolsRounded-subset.woff2"
    warnings: list[str] = []
    from fontTools.ttLib import TTFont

    with TTFont(str(out)) as font:
        if "fvar" not in font:
            warnings.append("可变轴 fvar 丢失，Material Symbols 不再是可变字体")
        order = set(font.getGlyphOrder())
        outputs = _liga_outputs(font)
        missing_glyph: list[str] = []
        no_outline: list[str] = []
        no_liga: list[str] = []
        no_fill: list[str] = []
        for name in sorted(icons):
            if name not in order:
                missing_glyph.append(name)
                continue
            if not _glyph_has_outline(font, name):
                no_outline.append(name)
            if name not in outputs:
                no_liga.append(name)
            if name in fills and f"{name}.fill" not in order:
                no_fill.append(name)
        for label, bag in [
            ("glyph 缺失", missing_glyph),
            ("无轮廓", no_outline),
            ("ligature 规则丢失", no_liga),
            ("fill 变体丢失", no_fill),
        ]:
            if bag:
                warnings.append(f"Material Symbols {label}: {', '.join(bag)}")
    return warnings


def check_harmony() -> list[str]:
    """自检 HarmonyOS 产物仍保留完整 CJK 覆盖。"""
    warnings: list[str] = []
    from fontTools.ttLib import TTFont

    for face in HARMONY_FACES:
        src = FONTS_DIR / face["src"]
        out = FONTS_DIR / face["out"]
        if not out.exists():
            warnings.append(f"{face['out']} 不存在")
            continue
        with TTFont(str(out)) as font:
            cmap = font.getBestCmap()
            if src.exists():
                with TTFont(str(src)) as src_font:
                    if len(cmap) < len(src_font.getBestCmap()) * 0.99:
                        warnings.append(f"{face['out']} CJK 覆盖疑似缩水: {len(cmap)} < {len(src_font.getBestCmap())}")
            elif len(cmap) < 20000:
                warnings.append(f"{face['out']} cmap 仅 {len(cmap)}，CJK 覆盖不足")
    return warnings


def check_maple() -> list[str]:
    """自检 Maple 产物保留拉丁与代码常用符号。"""
    warnings: list[str] = []
    from fontTools.ttLib import TTFont

    must_have = [0x61, 0x7A, 0x30, 0x39, 0x5F, 0x2500, 0x2588, 0x2192]
    for face in MAPLE_FACES:
        out = FONTS_DIR / face["out"]
        if not out.exists():
            warnings.append(f"{face['out']} 不存在")
            continue
        with TTFont(str(out)) as font:
            cmap = font.getBestCmap()
            for code in must_have:
                if code not in cmap:
                    warnings.append(f"{face['out']} 缺字符 U+{code:04X}")
    return warnings


# ---------------------------------------------------------------------------
# 主流程
# ---------------------------------------------------------------------------


def _format_size(size: int) -> str:
    if size < 0:
        return "源文件缺失"
    if size >= 1024 * 1024:
        return f"{size / 1024 / 1024:.2f} MiB ({size} B)"
    return f"{size / 1024:.1f} KiB ({size} B)"


def main() -> int:
    check_only = "--check-only" in sys.argv

    icons, missing, fills = collect_icon_names()
    ICON_LIST_FILE.write_text(
        json.dumps(
            {"icons": sorted(icons), "fills": sorted(fills), "not_in_source": sorted(missing)},
            ensure_ascii=False,
            indent=2,
        ),
        encoding="utf-8",
    )

    print(f"[图标] 收集到 {len(icons)} 个 Material Symbols 图标；源字体缺失 {len(missing)} 个：")
    if missing:
        print(f"        {', '.join(sorted(missing))}")

    if not check_only:
        print("\n[Maple Mono] 子集化……")
        maple_report = subset_maple()
        for name, src, out in maple_report:
            print(f"  {name}: {_format_size(src)} -> {_format_size(out)}")

        print("\n[HarmonyOS Sans SC] 全量转 WOFF2……")
        harmony_report = recompress_harmony()
        for name, src, out in harmony_report:
            print(f"  {name}: {_format_size(src)} -> {_format_size(out)}")

        print("\n[Material Symbols] 子集化……")
        ms_out, ms_src, ms_out_size, ms_count = subset_material_symbols(icons, fills)
        print(f"  {ms_out.name}: {_format_size(ms_src)} -> {_format_size(ms_out_size)}（{ms_count} 图标）")

    print("\n[自检]")
    warnings: list[str] = []
    warnings += check_material_symbols(icons, fills)
    warnings += check_harmony()
    warnings += check_maple()
    if warnings:
        print("存在告警：")
        for w in warnings:
            print(f"  - {w}")
        return 1
    print("  全部通过：图标 glyph / 轮廓 / ligature / 可变轴 / CJK 覆盖均正常。")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
