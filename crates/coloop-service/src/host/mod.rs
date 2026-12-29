//! 业务内核 Host：替代旧 Tauri 的 `AppHandle` / `State<AppState>`。
//!
//! - 持有权限门、运行表、连接表、维护记录与集成探测缓存等进程内状态；
//! - 经事件总线向所有已认证 WS 连接广播业务事件（事件名与 payload 与旧 `app.emit` 一致）；
//! - 任务栏 / 系统通知通过名为 `notice` 的事件推给壳，由壳调用原任务栏中心方法。

mod dispatch;
mod guards;
mod handlers;
mod helpers;
mod notify;
mod state;

pub use dispatch::*;
pub use guards::*;
pub use helpers::*;
pub use notify::*;
pub use state::*;
