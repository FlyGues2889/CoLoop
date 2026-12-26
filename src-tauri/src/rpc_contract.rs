//! 前后端单一 RPC 契约：扫描 `src-tauri/src` 里所有 `#[tauri::command]`，生成
//! `src/lib/rpcContract.generated.js`（命令名联合类型 + 每个命令的参数 / 返回类型 + 摘要）。
//!
//! - 前端 `src/lib/rpc.js` 的 `invokeRpc(name, args)` 只接受契约里登记的命令名；
//! - 单元测试 `rpc_contract_is_up_to_date` 校验仓库里的生成文件与源码一致：
//!   新增 / 重命名 / 改签名后运行 `COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract`
//!   重新生成，否则测试失败（防止契约漂移）。

use std::path::{Path, PathBuf};

/// 注入参数：由 Tauri 运行时提供，不属于前端传参
fn is_injected(ty: &str) -> bool {
    let t = ty.trim();
    t.starts_with("State<")
        || t == "AppHandle"
        || t.starts_with("AppHandle<")
        || t == "tauri::AppHandle"
        || t == "WebviewWindow"
        || t.starts_with("WebviewWindow<")
        || t == "tauri::WebviewWindow"
        || t == "Window"
        || t.starts_with("Window<")
}

/// Rust 类型 → TS 类型（只覆盖契约里用到的常见形态，其余归一为 unknown）
pub fn ts_type(ty: &str) -> String {
    let t = ty.trim();
    let t = t.trim_start_matches("&").trim();
    let t = t.trim_start_matches("'static ").trim();
    let base = match t {
        "String" | "str" => return "string".to_string(),
        "bool" => return "boolean".to_string(),
        "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize" | "f32"
        | "f64" => return "number".to_string(),
        "serde_json::Value" | "Value" => return "unknown".to_string(),
        _ => t,
    };
    if let Some(inner) = base.strip_prefix("Option<").and_then(|x| x.strip_suffix('>')) {
        return format!("{} | null", ts_type(inner));
    }
    if let Some(inner) = base.strip_prefix("Vec<").and_then(|x| x.strip_suffix('>')) {
        let it = ts_type(inner);
        return if it.contains(' ') { format!("({it})[]") } else { format!("{it}[]") };
    }
    if base.starts_with("HashMap<") || base.starts_with("BTreeMap<") {
        return "Record<string, unknown>".to_string();
    }
    "unknown".to_string()
}

/// 按顶层分隔符切分（忽略 `<>` `()` `[]` `{}` 内部的分隔符）
fn split_top_level(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut ang, mut par, mut brk, mut brc) = (0i32, 0i32, 0i32, 0i32);
    for ch in s.chars() {
        match ch {
            '<' => ang += 1,
            '>' => ang -= 1,
            '(' => par += 1,
            ')' => par -= 1,
            '[' => brk += 1,
            ']' => brk -= 1,
            '{' => brc += 1,
            '}' => brc -= 1,
            _ => {}
        }
        if ch == sep && ang == 0 && par == 0 && brk == 0 && brc == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct RpcParam {
    pub name: String,
    pub ts: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RpcCommandSpec {
    pub name: String,
    pub module: String,
    pub params: Vec<RpcParam>,
    pub returns: String,
    pub doc: String,
}

/// 解析一份 Rust 源码里所有 `#[tauri::command]`
pub fn parse_commands(source: &str, module: &str) -> Vec<RpcCommandSpec> {
    let lines: Vec<&str> = source.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i].trim();
        if line != "#[tauri::command]" {
            i += 1;
            continue;
        }
        // 摘要：紧邻命令属性的文档注释（向上收集 /// 行）
        let mut doc = String::new();
        let mut k = i;
        while k > 0 {
            let prev = lines[k - 1].trim();
            if prev.starts_with("///") {
                doc = format!("{} {}", prev.trim_start_matches("///").trim(), doc);
                k -= 1;
            } else {
                break;
            }
        }
        let doc = doc.trim().chars().take(120).collect::<String>();
        // 拼接到函数体开始的 `{`
        let mut sig = String::new();
        let mut j = i + 1;
        while j < lines.len() {
            sig.push_str(lines[j]);
            sig.push('\n');
            if let Some(pos) = sig.find("fn ") {
                let after = &sig[pos..];
                if let Some(open) = after.find('{') {
                    // 确保 `{` 是函数体而不是参数里的类型（参数里不会有 `{`）
                    let _ = open;
                    break;
                }
            }
            j += 1;
        }
        i = j + 1;
        let Some(fn_pos) = sig.find("fn ") else {
            continue;
        };
        let rest = &sig[fn_pos + 3..];
        let name_end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_string();
        if name.is_empty() {
            continue;
        }
        let after_name = &rest[name_end..];
        let Some(lp) = after_name.find('(') else {
            continue;
        };
        // 括号配对找参数列表
        let chars: Vec<char> = after_name[lp..].chars().collect();
        let mut depth = 0i32;
        let mut end = None;
        for (idx, ch) in chars.iter().enumerate() {
            if *ch == '(' {
                depth += 1;
            } else if *ch == ')' {
                depth -= 1;
                if depth == 0 {
                    end = Some(idx);
                    break;
                }
            }
        }
        let Some(end) = end else { continue };
        let args_text: String = chars[1..end].iter().collect();
        let tail: String = chars[end + 1..].iter().collect();
        let ret_raw = match tail.find("->") {
            Some(p) => {
                let r = &tail[p + 2..];
                let stop = r.find('{').unwrap_or(r.len());
                r[..stop].split_whitespace().collect::<Vec<_>>().join(" ")
            }
            None => "()".to_string(),
        };
        let mut params = Vec::new();
        for arg in split_top_level(&args_text, ',') {
            let a = arg.trim();
            if a.is_empty() || a == "_" {
                continue;
            }
            // 去掉参数属性（如 #[serde(...)]）
            let a = if a.starts_with("#[") {
                match a.find("] ") {
                    Some(p) => a[p + 2..].trim(),
                    None => continue,
                }
            } else {
                a
            };
            let Some((pname, pty)) = a.split_once(':') else {
                continue;
            };
            let pty = pty.trim();
            if is_injected(pty) {
                continue;
            }
            params.push(RpcParam {
                name: pname.trim().trim_start_matches("mut ").to_string(),
                ts: ts_type(pty),
            });
        }
        let returns = if ret_raw == "()" { "void".to_string() } else { ts_type(&ret_raw) };
        out.push(RpcCommandSpec {
            name,
            module: module.to_string(),
            params,
            returns,
            doc,
        });
    }
    out
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                collect_rs(&p, out);
            } else if p.extension().map(|x| x == "rs").unwrap_or(false) {
                out.push(p);
            }
        }
    }
}

/// 扫描整个 src 目录（lib.rs + commands/*.rs）
pub fn scan_contract() -> Vec<RpcCommandSpec> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    let lib = src.join("lib.rs");
    if lib.is_file() {
        files.push(lib);
    }
    let mut rest = Vec::new();
    collect_rs(&src.join("commands"), &mut rest);
    files.extend(rest);
    let mut all = Vec::new();
    for f in files {
        let module = if f.file_name().map(|x| x == "lib.rs").unwrap_or(false) {
            "root".to_string()
        } else {
            f.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()
        };
        if let Ok(text) = std::fs::read_to_string(&f) {
            all.extend(parse_commands(&text, &module));
        }
    }
    all
}

fn js_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ")
}

/// 渲染为前端 JS 契约模块
pub fn render_js(specs: &[RpcCommandSpec]) -> String {
    let mut out = String::new();
    out.push_str("// 本文件由 Rust 侧 rpc_contract 模块自动生成，请勿手改。\n");
    out.push_str("// 重新生成：在 src-tauri 下运行 COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract\n");
    out.push_str("// 单元测试 rpc_contract_is_up_to_date 会校验本文件与 #[tauri::command] 源码一致。\n\n");
    out.push_str("/** @typedef {{ name: RpcCommand, module: string, params: Array<{ name: string, type: string }>, returns: string, doc: string }} RpcSpec */\n\n");
    out.push_str("export const RPC_COMMANDS = [\n");
    for s in specs {
        out.push_str(&format!("  \"{}\",\n", s.name));
    }
    out.push_str("];\n\n");
    out.push_str("/** @type {Readonly<RpcCommand[]>} */\nexport const RPC_COMMAND_LIST = RPC_COMMANDS;\n\n");
    out.push_str("/** @type {Record<RpcCommand, RpcSpec>} */\nexport const RPC_SPECS = {\n");
    for s in specs {
        let params = s
            .params
            .iter()
            .map(|p| format!("{{ name: \"{}\", type: \"{}\" }}", js_escape(&p.name), js_escape(&p.ts)))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "  \"{}\": {{ name: \"{}\", module: \"{}\", params: [{}], returns: \"{}\", doc: \"{}\" }},\n",
            s.name,
            s.name,
            s.module,
            params,
            js_escape(&s.returns),
            js_escape(&s.doc),
        ));
    }
    out.push_str("};\n");
    out
}

pub fn generated_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("src")
        .join("lib")
        .join("rpcContract.generated.js")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_contract_is_up_to_date() {
        let specs = scan_contract();
        assert!(specs.len() >= 100, "expected >= 100 tauri commands, got {}", specs.len());
        let expected = render_js(&specs);
        let path = generated_path();
        if std::env::var("COLOOP_UPDATE_RPC_CONTRACT").ok().as_deref() == Some("1") {
            std::fs::write(&path, &expected).expect("write contract");
            return;
        }
        let actual = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            actual, expected,
            "src/lib/rpcContract.generated.js 与 #[tauri::command] 源码不一致：运行 COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract 重新生成"
        );
    }

    #[test]
    fn parses_types_and_skips_injected_params() {
        let src = r#"
/// 派发任务
#[tauri::command]
pub(crate) async fn task_demo(
    app: AppHandle,
    state: State<'_, AppState>,
    root: String,
    turn: u32,
    note: Option<String>,
    flags: Vec<String>,
) -> Result<serde_json::Value, String> {
    Ok(serde_json::Value::Null)
}
"#;
        let specs = parse_commands(src, "demo");
        assert_eq!(specs.len(), 1);
        let s = &specs[0];
        assert_eq!(s.name, "task_demo");
        assert_eq!(s.doc, "派发任务");
        assert_eq!(
            s.params,
            vec![
                RpcParam { name: "root".into(), ts: "string".into() },
                RpcParam { name: "turn".into(), ts: "number".into() },
                RpcParam { name: "note".into(), ts: "string | null".into() },
                RpcParam { name: "flags".into(), ts: "string[]".into() },
            ]
        );
        assert_eq!(s.returns, "unknown");
        assert_eq!(ts_type("bool"), "boolean");
        assert_eq!(ts_type("Option<Vec<u32>>"), "number[] | null");
    }
}