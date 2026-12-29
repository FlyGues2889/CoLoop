//! 自更新：查 GitHub Release → 下载新版单文件 exe → SHA256 校验 → 换掉自身并重启。
//!
//! 不用 tauri-plugin-updater：它在 Windows 上只支持 NSIS/MSI 安装包，本项目只发单文件 exe。
//! 仓库地址在构建期由 build.rs 从 `git remote get-url origin` 取（终端用户机器上不一定有 git）。
//! 新旧判定看 release 的发布时间与本地构建时间，**不比较版本号大小** —— 版本号怎么编号
//! 都排不出正确顺序时，按号比迟早会判错方向。

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::AppHandle;

use crate::download::{USER_AGENT, stream_download};

/// 取消标志：设置页点「取消下载」时置位，下载循环每个分块检查一次
static CANCEL_DOWNLOAD: AtomicBool = AtomicBool::new(false);

/// 构建期固化（见 build.rs）
const REPO: &str = env!("COLOOP_REPO");
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Release 资产命名约定：CoLoop-<版本>-windows-x64.exe
const ASSET_SUFFIX: &str = "-windows-x64.exe";
const ASSET_PATTERN: &str = r"CoLoop-(.+)-windows-x64\.exe";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// 下载中的临时文件与替换脚本都放系统临时目录
const NEW_EXE_NAME: &str = "coloop-new.exe";
const SCRIPT_NAME: &str = "coloop-update.bat";
/// 替换前把当前 exe 备份到同目录，失败时回滚
const BACKUP_NAME: &str = "coloop-old.exe";
const UPDATE_LOG_NAME: &str = "coloop-update.log";
/// move 覆盖重试次数（每次间隔 1 秒）
const MOVE_RETRY_LIMIT: u32 = 10;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub notes: String,
    pub download_url: String,
    pub expected_sha256: Option<String>,
}

/// 本程序的构建时间（秒级 epoch，构建期由 build.rs 写入）
const BUILD_TIME: &str = env!("COLOOP_BUILD_TIME");

fn build_time_epoch() -> Option<i64> {
    BUILD_TIME.trim().parse().ok()
}

/// release 的发布时间（RFC3339）→ epoch 秒
fn published_epoch(rfc3339: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(rfc3339.trim())
        .ok()
        .map(|t| t.timestamp())
}

/// 从 release notes 首行提取 `sha256: <64 位十六进制>`
fn extract_sha256(first_line: &str) -> Option<String> {
    let re = regex::Regex::new(r"(?i)sha256:\s*([0-9a-f]{64})").ok()?;
    let caps = re.captures(first_line)?;
    Some(caps.get(1)?.as_str().to_ascii_lowercase())
}

/// 新旧判定：同版本不再更新；发布时间不晚于本地构建时间不更新；其余新版本且发布更晚才更新。
fn has_update(
    latest_version: &str,
    current_version: &str,
    published: i64,
    build_time: i64,
) -> bool {
    latest_version.trim() != current_version.trim() && published > build_time
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

#[tauri::command]
pub async fn check_update() -> Result<UpdateInfo, String> {
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| format!("初始化网络客户端失败：{e}"))?;

    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("检查更新失败，请检查网络：{e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "检查更新失败：GitHub 返回 {}（仓库 {} 可能还没有发布版本）",
            resp.status().as_u16(),
            REPO
        ));
    }

    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("解析更新信息失败：{e}"))?;

    let notes = body["body"].as_str().unwrap_or("").to_string();

    let asset = body["assets"]
        .as_array()
        .and_then(|assets| {
            assets.iter().find(|a| {
                a["name"]
                    .as_str()
                    .is_some_and(|n| n.ends_with(ASSET_SUFFIX))
            })
        })
        .ok_or_else(|| format!("该版本没有找到 Windows 单文件资产（*{ASSET_SUFFIX}）"))?;

    let asset_name = asset["name"].as_str().unwrap_or_default();
    let re = regex::Regex::new(ASSET_PATTERN).map_err(|e| format!("资产名正则无效：{e}"))?;
    let latest_version = re
        .captures(asset_name)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| {
            format!("资产名不符合命名约定（应为 CoLoop-<版本>-windows-x64.exe）：{asset_name}")
        })?;

    let download_url = asset["browser_download_url"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    if download_url.is_empty() {
        return Err("该资产没有下载地址".to_string());
    }

    let expected_sha256 = notes.lines().next().and_then(extract_sha256);
    if expected_sha256.is_none() {
        coloop_core::log_warn!(
            "[updater] release notes 首行没有 sha256: <哈希>，本次跳过完整性校验"
        );
    }

    // 新旧按「发布时间 vs 本地构建时间」判定，不看版本号怎么编号：
    // 同一版本号不必再下一次，其余情况只要这一版发布得比我晚就是新版
    let published_at = body["published_at"].as_str().unwrap_or("");
    let published = published_epoch(published_at)
        .ok_or_else(|| format!("发布信息里的发布时间无法解析：{published_at}"))?;
    let build_time =
        build_time_epoch().ok_or_else(|| "本地构建时间缺失，无法比较新旧".to_string())?;

    Ok(UpdateInfo {
        has_update: has_update(&latest_version, CURRENT_VERSION, published, build_time),
        current_version: CURRENT_VERSION.to_string(),
        latest_version,
        notes,
        download_url,
        expected_sha256,
    })
}

#[tauri::command]
pub async fn download_update(
    app: AppHandle,
    url: String,
    expected_sha256: Option<String>,
) -> Result<String, String> {
    let target = temp_path(NEW_EXE_NAME);
    stream_download(
        &app,
        &url,
        &target,
        "update-download-progress",
        Some(&CANCEL_DOWNLOAD),
        expected_sha256.as_deref(),
    )
    .await?;
    Ok(target.to_string_lossy().to_string())
}

/// 取消正在进行的下载（下载循环每个分块检查一次标志）
#[tauri::command]
pub fn cancel_update_download() {
    CANCEL_DOWNLOAD.store(true, Ordering::SeqCst);
}

/// 批处理路径安全引用：包一层双引号，`%` 转义为 `%%`（批处理里 `%` 是特殊字符）。
fn batch_quote(path: &Path) -> String {
    let escaped = path.to_string_lossy().replace('%', "%%");
    format!("\"{escaped}\"")
}

/// 生成替换脚本（纯函数，便于单测）。
///
/// 流程：备份当前 exe → 等旧进程退出并重试 move 覆盖 → 成功启动新 exe、清理备份与脚本；
/// move 重试耗尽则回滚备份、启动旧版、弹错误提示并写日志，最后清理临时文件。
fn build_replace_script(
    new_exe: &Path,
    current_exe: &Path,
    backup_exe: &Path,
    log_path: &Path,
) -> String {
    let new = batch_quote(new_exe);
    let cur = batch_quote(current_exe);
    let bak = batch_quote(backup_exe);
    let log = batch_quote(log_path);
    let message = "CoLoop 更新失败：新版本替换未成功，已恢复旧版本。请手动下载最新版。";

    format!(
        "@echo off\r\n\
         chcp 65001 >nul\r\n\
         setlocal\r\n\
         set NEW={new}\r\n\
         set CUR={cur}\r\n\
         set BAK={bak}\r\n\
         set LOG={log}\r\n\
         copy /y %CUR% %BAK% >nul\r\n\
         set /a tries=0\r\n\
         :retry\r\n\
         move /y %NEW% %CUR% >nul\r\n\
         if not errorlevel 1 goto success\r\n\
         set /a tries+=1\r\n\
         if {limit} leq %%tries%% goto failure\r\n\
         timeout /t 1 /nobreak >nul\r\n\
         goto retry\r\n\
         :success\r\n\
         start \"\" %CUR%\r\n\
         del %BAK% 2>nul\r\n\
         del %NEW% 2>nul\r\n\
         del \"%%~f0\"\r\n\
         exit /b 0\r\n\
         :failure\r\n\
         copy /y %BAK% %CUR% >nul\r\n\
         start \"\" %CUR%\r\n\
         echo [%%date%% %%time%%] replace failed, rolled back to backup >> %LOG%\r\n\
         powershell -NoProfile -WindowStyle Hidden -Command \"[System.Reflection.Assembly]::LoadWithPartialName('System.Windows.Forms') | Out-Null; [System.Windows.Forms.MessageBox]::Show('{message}') | Out-Null\"\r\n\
         del %BAK% 2>nul\r\n\
         del %NEW% 2>nul\r\n\
         del \"%%~f0\"\r\n\
         exit /b 1\r\n",
        limit = MOVE_RETRY_LIMIT,
        new = new,
        cur = cur,
        bak = bak,
        log = log,
        message = message,
    )
}

/// 换掉正在运行的 exe 并重启。
/// 运行中的 exe 被系统锁定，自己覆盖不了自己，所以交给一个延迟脚本：
/// 等本进程退出 → move 覆盖 → 重新启动。
#[tauri::command]
pub async fn replace_and_restart(app: AppHandle) -> Result<(), String> {
    let new_exe = temp_path(NEW_EXE_NAME);
    if !new_exe.exists() {
        return Err("没有已下载的更新文件，请先下载".to_string());
    }
    let current_exe = std::env::current_exe().map_err(|e| format!("取当前程序路径失败：{e}"))?;
    let backup_exe = current_exe
        .parent()
        .ok_or_else(|| "当前程序所在目录缺失".to_string())?
        .join(BACKUP_NAME);
    let log_path = temp_path(UPDATE_LOG_NAME);

    // 退出前先清理：取消运行任务、停本地服务，给任务落盘一点时间。
    // std::process::exit 不会触发窗口关闭拦截，所以这里显式走一遍清理。
    crate::cleanup_for_update(&app);
    tokio::time::sleep(Duration::from_secs(2)).await;

    let script_path = temp_path(SCRIPT_NAME);
    let script = build_replace_script(&new_exe, &current_exe, &backup_exe, &log_path);
    std::fs::write(&script_path, script).map_err(|e| format!("写入更新脚本失败：{e}"))?;

    spawn_script(&script_path)?;
    std::process::exit(0);
}

#[cfg(windows)]
fn spawn_script(script_path: &PathBuf) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // .bat 不能直接 CreateProcess，须经 cmd /C；CREATE_NO_WINDOW 避免弹一下黑框
    std::process::Command::new("cmd")
        .arg("/C")
        .arg(script_path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("启动更新脚本失败：{e}"))?;
    Ok(())
}

#[cfg(not(windows))]
fn spawn_script(_script_path: &PathBuf) -> Result<(), String> {
    Err("当前平台暂不支持自动替换，请手动下载新版本".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_publish_time() {
        assert_eq!(published_epoch("2026-09-27T12:34:56Z"), Some(1_790_512_496));
        // 带时区偏移的写法等价
        assert_eq!(
            published_epoch("2026-09-27T20:34:56+08:00"),
            Some(1_790_512_496)
        );
        assert_eq!(published_epoch("1970-01-01T00:00:00Z"), Some(0));
        // 解析不了就返回 None，调用方报错而不是猜
        assert_eq!(published_epoch(""), None);
        assert_eq!(published_epoch("2026-09-27"), None);
    }

    #[test]
    fn build_time_epoch_parses_or_none() {
        assert_eq!(build_time_epoch(), BUILD_TIME.trim().parse::<i64>().ok());
        // 直接覆盖纯函数口径：合法数字 / 空串 / 非法串
        let parse = |s: &str| s.trim().parse::<i64>().ok();
        assert_eq!(parse("1790512496"), Some(1_790_512_496));
        assert_eq!(parse(""), None);
        assert_eq!(parse("abc"), None);
    }

    #[test]
    fn sha256_is_read_from_first_line() {
        let line = "sha256: 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            extract_sha256(line).as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        // 大写也认，统一转小写
        let upper = extract_sha256(
            "SHA256: ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789",
        );
        assert_eq!(
            upper.as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        // 前后空白容忍
        let padded = extract_sha256(
            "   sha256: 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  ",
        );
        assert!(padded.is_some());
        // 多个匹配取第一个
        let multi = extract_sha256(
            "sha256: 0000000000000000000000000000000000000000000000000000000000000000 sha256: 1111111111111111111111111111111111111111111111111111111111111111",
        );
        assert_eq!(
            multi.as_deref(),
            Some("0000000000000000000000000000000000000000000000000000000000000000")
        );
        // 没有哈希时返回 None（调用方跳过校验）
        assert!(extract_sha256("本版修复若干问题").is_none());
        // 长度不足 64 位不算匹配
        assert!(extract_sha256("sha256: abc123").is_none());
    }

    #[test]
    fn update_decision_rules() {
        // 同版本不再更新
        assert!(!has_update("0.4.0", "0.4.0", 2000, 1000));
        // 发布时间不晚于构建时间不更新
        assert!(!has_update("0.3.0", "0.4.0", 500, 1000));
        assert!(!has_update("0.4.0", "0.3.0", 1000, 1000));
        // 新版本且发布更晚才更新
        assert!(has_update("0.4.0", "0.3.0", 2000, 1000));
        // 版本号两端空白容忍
        assert!(has_update(" 0.4.0 ", "0.3.0", 2000, 1000));
    }

    #[test]
    fn replace_script_covers_backup_recovery_and_prompt() {
        let tmp = std::env::temp_dir();
        let new = tmp.join("coloop-new.exe");
        let cur = tmp.join("CoLoop App").join("CoLoop.exe");
        let bak = tmp.join("CoLoop App").join("coloop-old.exe");
        let log = tmp.join("coloop-update.log");
        let script = build_replace_script(&new, &cur, &bak, &log);

        // 备份、move 重试、成功启动、失败回滚、提示、日志都在
        assert!(script.contains("copy /y %CUR% %BAK%"));
        assert!(script.contains("move /y %NEW% %CUR%"));
        assert!(script.contains("goto success"));
        assert!(script.contains("goto failure"));
        assert!(script.contains("copy /y %BAK% %CUR%"));
        assert!(script.contains("start \"\" %CUR%"));
        assert!(script.contains("coloop-old.exe"));
        assert!(script.contains("coloop-update.log"));
        assert!(script.contains("MessageBox"));
        // 路径带引号，含空格的路径也能正确引用
        assert!(script.contains(&format!("\"{}\"", cur.display())));
        assert!(script.contains(&format!("\"{}\"", new.display())));
        // 重试次数写进脚本
        assert!(script.contains(&format!("{}", MOVE_RETRY_LIMIT)));
        // 成功与失败分支都清理新临时文件与脚本本身
        assert_eq!(script.matches("del %NEW%").count(), 2);
        assert_eq!(script.matches("%~f0").count(), 2);
    }
}
