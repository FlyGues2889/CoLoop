// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // 作为内置 MCP stdio 服务被 Agent 拉起时，不进入 Tauri 界面
    if std::env::args()
        .skip(1)
        .any(|a| a == coloop_core::scope_mcp::MCP_FLAG)
    {
        coloop_core::scope_mcp::run_stdio();
        return;
    }
    coloop_lib::run()
}
