use std::time::Duration;

/// 终端输出环形缓冲上限（200KB），供离开页签后回来重放
pub(crate) const BUFFER_LIMIT: usize = 200 * 1024;
/// 单文件内容读取上限（512KB）
pub(crate) const FILE_LIMIT: usize = 512 * 1024;
/// 全量 diff 文本上限（300k）
pub(crate) const DIFF_LIMIT: usize = 300_000;
/// `gh pr create` 超时
pub(crate) const GH_TIMEOUT: Duration = Duration::from_secs(60);
/// gh 登录状态缓存时长（60 秒）
pub(crate) const GH_CACHE_TTL: Duration = Duration::from_secs(60);
