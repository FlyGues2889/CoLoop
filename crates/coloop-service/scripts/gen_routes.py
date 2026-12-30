# -*- coding: utf-8 -*-
"""生成 routes_table.rs：把服务端命令接入路由注册表。

数据源：
- 旧契约 `src/lib/rpcContract.generated.js`：参数名 / TS 类型 / 返回 TS 类型 / 摘要 / 模块；
- 服务端 Rust 源码：是否 is_async、Rust 入参类型、Rust 返回类型，用于绑定与序列化。

壳命令（app_ready / pick_cli_file / pick_project_folder）不进路由表。
"""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SRC = ROOT / "crates" / "coloop-service" / "src"
OLD_CONTRACT = ROOT / "src" / "lib" / "rpcContract.generated.js"

SHELL = {"app_ready", "pick_cli_file", "pick_project_folder"}

# 模块名 → Rust 调用路径
def call_path(module: str, name: str) -> str:
    if module == "root":
        return f"crate::host::{name}"
    return f"crate::commands::{module}::{name}"


# ---------- 1. 解析旧契约 JS ----------
def parse_old_contract() -> dict:
    text = OLD_CONTRACT.read_text(encoding="utf-8")
    specs = {}
    specs_block = text.split("RPC_SPECS", 1)[1]
    for m in re.finditer(r'\n  "(\w+)":\s*\{', specs_block):
        name = m.group(1)
        chunk = specs_block[m.start(): m.start() + 600]
        module = re.search(r'module:\s*"([^"]*)"', chunk)
        returns = re.search(r'returns:\s*"([^"]*)"', chunk)
        doc = re.search(r'doc:\s*"((?:[^"\\]|\\.)*)"', chunk)
        pm = re.search(r'params:\s*\[(.*?)\],\s*returns', chunk)
        params_list = []
        if pm:
            for x in re.finditer(r'\{\s*name:\s*"([^"]+)",\s*type:\s*"([^"]*)"\s*\}', pm.group(1)):
                params_list.append({"name": x.group(1), "ts": x.group(2)})
        specs[name] = {
            "module": module.group(1) if module else "root",
            "params": params_list,
            "returns": returns.group(1) if returns else "unknown",
            "doc": (doc.group(1) if doc else "").replace('\\"', '"').replace("\\n", " "),
        }
    return specs


# ---------- 2. 解析服务端 Rust 签名 ----------
def split_top_level(s: str, sep: str = ","):
    out, cur = [], ""
    depth = 0
    for ch in s:
        if ch in "<([{":
            depth += 1
        elif ch in ">)]}":
            depth -= 1
        if ch == sep and depth == 0:
            out.append(cur)
            cur = ""
        else:
            cur += ch
    if cur.strip():
        out.append(cur)
    return out


def parse_signature(text: str, name: str):
    """返回 dict(is_async, ret, takes_host, params=[(rust_name, rust_type)])；找不到返回 None。"""
    m = re.search(r"(?:pub(?:\(crate\))?\s+)?(async\s+)?fn\s+" + re.escape(name) + r"\s*\(", text)
    if not m:
        return None
    is_async = bool(m.group(1))
    start = m.end() - 1
    depth = 0
    i = start
    while i < len(text):
        if text[i] == "(":
            depth += 1
        elif text[i] == ")":
            depth -= 1
            if depth == 0:
                break
        i += 1
    args_text = text[start + 1 : i]
    tail = text[i + 1 :]
    ret = "()"
    rm = re.match(r"\s*->\s*([^\{]+?)(?:where|\{)", tail)
    if rm:
        ret = rm.group(1).strip()
    params = []
    takes_host = False
    for arg in split_top_level(args_text):
        arg = arg.strip()
        if not arg:
            continue
        if "#[" in arg:
            arg = arg.split("] ", 1)[-1].strip()
        if ":" not in arg:
            continue
        pname, ptype = arg.split(":", 1)
        pname = pname.strip().removeprefix("r#").removeprefix("mut ").strip()
        ptype = ptype.strip()
        if pname == "host":
            takes_host = True
            continue
        params.append((pname, ptype))
    return {"is_async": is_async, "ret": ret, "takes_host": takes_host, "params": params}


def collect_rust_sigs():
    sigs = {}
    for f in SRC.glob("commands/*.rs"):
        text = f.read_text(encoding="utf-8")
        for m in re.finditer(r"fn\s+(\w+)\s*\(", text):
            name = m.group(1)
            sig = parse_signature(text, name)
            if sig:
                sigs[name] = sig
    # host 级命令
    host_text = (SRC / "host.rs").read_text(encoding="utf-8")
    for name in ("run_task", "answer_permission", "answer_elicitation", "answer_scope_request"):
        sig = parse_signature(host_text, name)
        if sig:
            sigs[name] = sig
    return sigs


# ---------- 3. 类型分类 ----------
NUM = {"u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize", "f32", "f64"}

def classify(ty: str):
    t = ty.strip().strip("&").strip()
    t = t.removeprefix("r#").strip()
    if t in ("String", "str"):
        return "str"
    if t == "bool":
        return "bool"
    if t in NUM:
        return "num"
    if t in ("serde_json::Value", "Value"):
        return "value"
    if t == "Vec<String>":
        return "vec_str"
    om = re.match(r"Option<(.+)>$", t)
    if om:
        inner = classify(om.group(1).strip())
        return "opt_" + inner
    if t == "Vec<String>":
        return "vec_str"
    return "deser:" + t


def extract_expr(kind: str, pname: str, rust_ty: str) -> str:
    match kind:
        case "str":
            return f'routes::need_str(&params, "{pname}")'
        case "opt_str":
            return f'routes::opt_str(&params, "{pname}")'
        case "bool":
            return f'routes::need_bool(&params, "{pname}")'
        case "opt_bool":
            return f'routes::opt_bool(&params, "{pname}")'
        case "num":
            return f'routes::need_u64(&params, "{pname}")'
        case "opt_num":
            return f'routes::opt_u64(&params, "{pname}")'
        case "value":
            return f'routes::need_value(&params, "{pname}")'
        case "opt_value":
            return f'routes::opt_value(&params, "{pname}")'
        case "vec_str":
            return f'routes::need_vec_str(&params, "{pname}")'
        case "opt_vec_str":
            return f'routes::opt_vec_str(&params, "{pname}")'
        case k if k.startswith("deser:"):
            return f'routes::need_deser::<{rust_ty}>(&params, "{pname}")'
        case k if k.startswith("opt_deser:"):
            return f'routes::opt_deser::<{rust_ty}>(&params, "{pname}")'
    raise ValueError(kind)


def num_cast(kind: str, rust_ty: str) -> str:
    if rust_ty.strip() in ("usize", "u16", "u32", "i32", "i64", "isize"):
        return f" as {rust_ty.strip()}"
    return ""


def main():
    specs = parse_old_contract()
    sigs = collect_rust_sigs()

    routes = []
    missing = []
    for name, sp in specs.items():
        if name in SHELL:
            continue
        sig = sigs.get(name)
        if sig is None:
            missing.append(name)
            continue
        routes.append((name, sp, sig))

    print(f"contract specs: {len(specs)}, routes: {len(routes)}, missing: {missing}")
    out = {"routes": [], "missing": missing}
    for name, sp, sig in routes:
        out["routes"].append({
            "name": name, "module": sp["module"], "is_async": sig["is_async"],
            "takes_host": sig["takes_host"], "ret": sig["ret"],
            "params": [{"name": n, "ty": t} for n, t in sig["params"]],
            "spec_params": sp["params"], "returns": sp["returns"], "doc": sp["doc"],
        })
    (Path(__file__).parent / "routes_spec.json").write_text(
        json.dumps(out, ensure_ascii=False, indent=2), encoding="utf-8")
    emit_routes_table(out["routes"])


# ---------- 4. 生成 routes_table.rs ----------

LOCAL_ONLY = {
    "task_terminal_open", "task_terminal_write", "task_terminal_resize",
    "task_terminal_close", "task_terminal_attach",
    "cli_override_save", "cli_reset", "cli_restart_processes", "cli_install",
    "acp_custom_save", "acp_custom_delete",
    "service_remote_get", "service_remote_set", "service_pair_start",
    "service_devices", "service_device_revoke",
}

NUM_TYPES = {"u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize", "f32", "f64"}

# 结构体类型 → 路由表内可解析的全限定路径
TYPE_QMAP = {
    "gate::GateConfig": "crate::gate::GateConfig",
    "Contract": "coloop_core::contract::Contract",
    "KnowledgeItem": "coloop_core::knowledge::KnowledgeItem",
    "MemoryPatch": "coloop_core::memory::MemoryPatch",
    "SectorConfig": "coloop_core::project::SectorConfig",
    "MergeOpt": "crate::commands::orchestrator::MergeOpt",
    "TaskRunOverrides": "crate::commands::orchestrator::TaskRunOverrides",
}


def qualify(ty: str) -> str:
    t = ty.strip().strip("&").strip().removeprefix("r#").strip()
    if t in TYPE_QMAP:
        return TYPE_QMAP[t]
    om = re.match(r"Option<(.+)>$", t)
    if om:
        inner = om.group(1).strip()
        if inner in TYPE_QMAP:
            return f"Option<{TYPE_QMAP[inner]}>"
    return t


def rust_escape(s: str) -> str:
    return s.replace("\\", "\\\\").replace('"', '\\"')


def classify(ty: str):
    t = ty.strip().strip("&").strip().removeprefix("r#").strip()
    if t in ("String", "str"):
        return "str"
    if t == "bool":
        return "bool"
    if t in NUM_TYPES:
        return "num"
    if t in ("serde_json::Value", "Value"):
        return "value"
    if t == "Vec<String>":
        return "vec_str"
    om = re.match(r"Option<(.+)>$", t)
    if om:
        return "opt_" + classify(om.group(1).strip())
    if t.startswith("Option<"):
        return "opt_deser:" + t[len("Option<"):-1].strip()
    return "deser:" + t


def arg_binding(name: str, ty: str) -> str:
    kind = classify(ty)
    cast = ""
    t = qualify(ty)
    plain = ty.strip().strip("&").strip()
    if kind == "num":
        cast = f" as {plain}"
    elif kind == "opt_num":
        inner = plain[len("Option<"):-1].strip()
        cast = f".map(|v| v as {inner})"
    def e(expr: str) -> str:
        return f"{expr}?"
    if kind == "str":
        return e(f'crate::routes::need_str(&params, "{name}")')
    if kind == "opt_str":
        return e(f'crate::routes::opt_str(&params, "{name}")')
    if kind == "bool":
        return e(f'crate::routes::need_bool(&params, "{name}")')
    if kind == "opt_bool":
        return e(f'crate::routes::opt_bool(&params, "{name}")')
    if kind == "num":
        return f'crate::routes::need_u64(&params, "{name}")?{cast}'
    if kind == "opt_num":
        inner = plain[len("Option<"):-1].strip()
        return f'crate::routes::opt_u64(&params, "{name}")?.map(|v| v as {inner})'
    if kind == "value":
        return e(f'crate::routes::need_value(&params, "{name}")')
    if kind == "opt_value":
        return e(f'crate::routes::opt_value(&params, "{name}")')
    if kind == "vec_str":
        return e(f'crate::routes::need_vec_str(&params, "{name}")')
    if kind == "opt_vec_str":
        return e(f'crate::routes::opt_vec_str(&params, "{name}")')
    if kind.startswith("deser:"):
        return e(f'crate::routes::need_deser::<{t}>(&params, "{name}")')
    if kind.startswith("opt_deser:"):
        inner = plain[len("Option<"):-1].strip()
        return e(f'crate::routes::opt_deser::<{TYPE_QMAP.get(inner, inner)}>(&params, "{name}")')
    raise ValueError(kind)


def split_result(ret: str):
    rm = re.match(r"Result<(.+),\s*.+>$", ret.strip())
    if rm:
        return rm.group(1).strip(), True
    return ret.strip(), False


def emit_routes_table(routes: list):
    lines = ["// 路由表由 scripts/gen_routes.py 自动生成，请勿手改。", ""]
    lines.append("#[allow(clippy::map_identity)]")
    lines.append("#[rustfmt::skip]")
    lines.append("pub static ROUTES: &[Route] = &[")
    for r in routes:
        name = r["name"]
        module = r["module"]
        target = call_path(module, name)
        params = ", ".join(arg_binding(p["name"], p["ty"]) for p in r["params"])
        host_param = "host" if r["takes_host"] else "_host"
        params_param = "params" if r["params"] else "_params"
        host_arg = "host, " if r["takes_host"] else ""
        args = host_arg + params
        inner, fallible = split_result(r["ret"])
        await_suffix = ".await" if r["is_async"] else ""
        spec_params = ", ".join(
            f'RouteParam {{ name: "{p["name"].removeprefix("r#")}", ts: "{p["ts"]}" }}'
            for p in r["spec_params"]
        )
        lo = "true" if name in LOCAL_ONLY else "false"
        call = f"{target}({args}){await_suffix}"
        if fallible:
            body = f"let out = {call}.map_err(crate::routes::internal_err)?;"
        else:
            body = f"let out = {call};"
        body += "\n        Ok(serde_json::to_value(out).map_err(|e| crate::routes::RpcError::internal(e.to_string()))?)"
        lines.append("    Route {")
        lines.append(
            f'        spec: RouteSpec {{ name: "{name}", module: "{module}", params: &[{spec_params}], result: "{r["returns"]}", doc: "{rust_escape(r["doc"])}", local_only: {lo} }},'
        )
        lines.append(
            f"        handler: |{host_param}, {params_param}| Box::pin(async move {{\n        {body}\n        }}),"
        )
        lines.append("    },")
    lines.append("];")
    out = "\n".join(lines) + "\n"
    (Path(__file__).parent.parent / "src" / "routes_table.rs").write_text(
        out, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
