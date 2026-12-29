//! CoLoop 本地服务：业务内核（会话编排 / 权限门 / 任务元数据）与传输层
//! （HTTP / WebSocket JSON-RPC）。
//!
//! 5A 起业务行为全部在本 crate；Tauri 侧只保留窗口、托盘、系统通知等壳能力。

// ---------- 业务内核 ----------
pub mod collab;
pub mod combo;
pub mod commands;
pub mod contract_verify;
pub mod gate;
pub mod gitmaint;
pub mod host;
pub mod manifest;
pub mod routes;
pub mod rpc_contract;
pub mod session;
pub mod settlement;
pub mod taskmeta;

// ---------- 传输层 ----------
pub mod config;
pub mod crypto;
pub mod devices;
pub mod http;
pub mod net_ifaces;
pub mod pairing;
pub mod protocol;
pub mod registry;
pub mod remote_pref;
pub mod server;
pub mod service_file;
pub mod state;
pub mod static_files;
pub mod stream;
pub mod ws;

// ---------- 对外类型 ----------
pub use config::{
    BindConfig, BoundInfo, DEFAULT_PREFER_PORT, DeviceInfo, Identity, PairStart, ServerConfig,
};
pub use host::{AppState, Host, NoticeKind, NoticeOp};
pub use protocol::{HostEvent, Role, RpcError, RpcErrorCode, RpcHost};
pub use remote_pref::{DEFAULT_PORT, RemotePref, bind_from_pref};
pub use server::{ServerHandle, start_server};

// ---------- 命令模块共用的 prelude ----------
pub mod prelude {
    pub use coloop_core::agent::AgentId;
    pub use coloop_core::audit::{AuditStore, EventRow, SessionSummary, VerdictRow, VerdictStats};
    pub use coloop_core::check::{
        self, AgentCheck, CheckRecord, check_agent, data_dir, load_check_record, save_check_record,
        setup_env,
    };
    pub use coloop_core::cli::{self, CliStatus, ProcessRestartReport, ResetReport};
    pub use coloop_core::contract::{self, Contract};
    pub use coloop_core::gitops::{
        self, CommitOutcome, MergePlan, MergeResult, PrecheckResult, StashOutcome,
        abort_worktree_merge, branch_exists, branch_merge, branch_precheck, cleanup_merged_branch,
        commit_paths, commit_paths_as_user, commit_task_worktree, current_branch, delete_branch,
        dirty_paths, ensure_task_worktree, finalize_worktree_merge, has_unmerged_conflicts,
        is_git_repo, isolation_dir, isolation_root, merge_head_exists, merge_plan, path_key,
        prune_stale_worktrees, resolve_worktree_path, restore_stash, rev_parse, stash_dirty,
        unmerged_paths, worktree_add, worktree_merge_main, worktree_of, worktree_remove_force,
    };
    pub use coloop_core::integrations;
    pub use coloop_core::journal;
    pub use coloop_core::knowledge::{self, KnowledgeItem};
    pub use coloop_core::memory::{self, MemoryPatch, ProjectMemory};
    pub use coloop_core::models::{self, AgentModelInfo};
    pub use coloop_core::policy::{self, Policy};
    pub use coloop_core::project::{
        self, CommitInfo, ProjectEntry, ProjectInfo, SectorConfig, forget_project, load_projects,
        remember_project, scan_project,
    };
    pub use coloop_core::runner::{
        self, AskAnswer, AskHandler, AskPrompt, ElicitationAnswer, ElicitationAnswerKind,
        ElicitationHandler, ElicitationPrompt, EventHandler, PermissionMode, RunOutcome,
        RunRequest, run_session,
    };
    pub use coloop_core::task::{self, SectorProposal, Task};

    pub use coloop_core::scope_mcp;

    pub use super::contract_verify;
    pub use super::gate;
    pub use super::gitmaint;
    pub use super::host::{
        CLOSING, Host, MAIN_GIT_LOCK, NoticeKind, NoticeOp, RunningGuard, UNATTENDED_LOCK,
        check_record_expired, clean_dir, clear_unattended, dispatch_to_agent, emit_task_changed,
        ensure_agent_ready, load_unattended, notify_cascaded, notify_status, save_unattended,
        taskbar_notify, workbuddy_guard,
    };
    pub use super::session;
    pub use super::taskmeta;

    pub use serde::Serialize;
    pub use std::collections::{HashMap, HashSet};
    pub use std::path::{Path, PathBuf};
    pub use std::sync::atomic::Ordering;
    pub use std::sync::{Arc, Mutex};
    pub use std::time::Duration;
}

// 让 `use crate::*;` 在命令模块里直接拿到 prelude 与本地类型。
pub use prelude::*;
