//! 前后端单一 RPC 契约：从路由表 [`crate::routes::ROUTES`] 渲染
//! `src/lib/rpcContract.generated.js`（命令名联合类型 + 每个命令的参数 / 返回类型 + 摘要）。
//!
//! - 前端 `src/lib/rpc.js` 的 `invokeRpc(name, args)` 只接受契约里登记的命令名；
//! - 单元测试 `rpc_contract_is_up_to_date` 校验仓库里的生成文件与路由表一致：
//!   新增 / 重命名 / 改签名后运行 `COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract`
//!   重新生成，否则测试失败（防止契约漂移）。
//!
//! 路由表是契约唯一数据源：在 [`crate::routes`] 注册新命令后，契约自动纳入，无需另改本文件。

use std::path::{Path, PathBuf};

/// 单条命令的契约描述（与旧 Tauri 解析产物结构一致）。
#[derive(Debug, Clone, PartialEq)]
pub struct RpcParam {
    pub name: String,
    pub ts: String,
}

/// 单条命令的契约描述。
#[derive(Debug, Clone, PartialEq)]
pub struct RpcCommandSpec {
    pub name: String,
    pub module: String,
    pub params: Vec<RpcParam>,
    pub returns: String,
    pub doc: String,
}

/// 把路由表转换成契约描述（保持旧产物字段顺序与命名）。
pub fn specs_from_routes() -> Vec<RpcCommandSpec> {
    crate::routes::ROUTES
        .iter()
        .map(|r| RpcCommandSpec {
            name: r.spec.name.to_string(),
            module: r.spec.module.to_string(),
            params: r
                .spec
                .params
                .iter()
                .map(|p| RpcParam {
                    name: p.name.to_string(),
                    ts: p.ts.to_string(),
                })
                .collect(),
            returns: r.spec.result.to_string(),
            doc: r.spec.doc.to_string(),
        })
        .collect()
}

fn js_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
}

/// 渲染为前端 JS 契约模块（文本形状与旧产物一致：LF 行尾）。
pub fn render_js(specs: &[RpcCommandSpec]) -> String {
    let mut out = String::new();
    out.push_str("// 本文件由 Rust 侧 rpc_contract 模块自动生成，请勿手改。\n");
    out.push_str("// 重新生成：在 coloop-service 下运行 COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract\n");
    out.push_str("// 单元测试 rpc_contract_is_up_to_date 会校验本文件与路由表源码一致。\n\n");
    out.push_str("/** @typedef {{ name: RpcCommand, module: string, params: Array<{ name: string, type: string }>, returns: string, doc: string }} RpcSpec */\n\n");
    out.push_str("export const RPC_COMMANDS = [\n");
    for s in specs {
        out.push_str(&format!("  \"{}\",\n", s.name));
    }
    out.push_str("];\n\n");
    out.push_str(
        "/** @type {Readonly<RpcCommand[]>} */\nexport const RPC_COMMAND_LIST = RPC_COMMANDS;\n\n",
    );
    out.push_str("/** @type {Record<RpcCommand, RpcSpec>} */\nexport const RPC_SPECS = {\n");
    for s in specs {
        let params = s
            .params
            .iter()
            .map(|p| {
                format!(
                    "{{ name: \"{}\", type: \"{}\" }}",
                    js_escape(&p.name),
                    js_escape(&p.ts)
                )
            })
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

/// 生成文件路径：仓库根 `src/lib/rpcContract.generated.js`。
pub fn generated_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("src")
        .join("lib")
        .join("rpcContract.generated.js")
}

/// 检查契约产物与路由表是否一致；不一致返回带修复指引的错误。
/// 供服务内测试与壳侧薄测试共同调用。
pub fn check_up_to_date() -> Result<(), String> {
    let specs = specs_from_routes();
    if specs.len() < 100 {
        return Err(format!("expected >= 100 routes, got {}", specs.len()));
    }
    let expected = render_js(&specs);
    let path = generated_path();
    if std::env::var("COLOOP_UPDATE_RPC_CONTRACT").ok().as_deref() == Some("1") {
        std::fs::write(&path, &expected).expect("write contract");
        return Ok(());
    }
    // 统一按 LF 比较：Windows checkout 若开启 core.autocrlf 会把生成文件换成 CRLF，
    // 内容本身没漂移，不应因此误报「契约不一致」。
    let actual = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if actual == expected.replace("\r\n", "\n") {
        Ok(())
    } else {
        Err("src/lib/rpcContract.generated.js 与路由表不一致：运行 COLOOP_UPDATE_RPC_CONTRACT=1 cargo test rpc_contract 重新生成".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_contract_is_up_to_date() {
        assert!(
            check_up_to_date().is_ok(),
            "{}",
            check_up_to_date().unwrap_err()
        );
    }
}
