// 前端 RPC 入口：命令名必须来自生成的契约（rpcContract.generated.js），
// 防止调用不存在的后端命令，或在后端改名 / 改签名后契约漂移。
// 契约由 Rust 侧 rpc_contract 模块扫描 #[tauri::command] 生成，单元测试会校验其与源码一致。
import { invoke } from "@tauri-apps/api/core";
import { RPC_COMMANDS } from "./rpcContract.generated.js";

const KNOWN = new Set(RPC_COMMANDS);

export function isRpcCommand(name) {
  return KNOWN.has(name);
}

export function invokeRpc(name, args = {}) {
  if (!KNOWN.has(name)) {
    return Promise.reject(new Error(`未知 RPC 命令：${name}（不在 src/lib/rpcContract.generated.js 中）`));
  }
  return invoke(name, args);
}

export { RPC_COMMANDS };