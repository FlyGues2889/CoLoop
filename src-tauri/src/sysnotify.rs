//! 系统通知。
//!
//! Windows 下不再走 tauri-plugin-notification：它在 `target\debug` / `target\release` 里运行时
//! 不会设置应用自己的 AppUserModelID，notify-rust 会退回 PowerShell 的 AUMID；Win11 对这类
//! 未登记的 AUMID 不弹横幅（show() 仍然返回 Ok），待审批等后台通知就会静默丢失。
//! 这里统一使用应用自己的 AUMID，并在首次发送前写入 `HKCU\Software\Classes\AppUserModelId`
//! 完成登记，开发运行和安装后都能正常弹出。
//!
//! 任务栏闪烁（FlashWindowEx）与 Toast 解耦：由 `taskbar::notify` 统一决定是否闪、
//! 如何避免重复闪；这里只暴露「弹 Toast」和「闪/停」两个原子能力。

#[cfg(not(windows))]
use tauri::AppHandle;

/// 只弹系统 Toast，不操作任务栏（前后台判断与去重交给 taskbar 模块）
#[cfg(windows)]
pub fn show_toast(title: &str, body: &str) {
    imp::show(title, body);
}

#[cfg(not(windows))]
pub fn show_plugin(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    let _ = app.notification().builder().title(title).body(body).show();
}

/// 主窗口不在前台时闪烁任务栏按钮；返回是否真的触发了闪烁（已在前台返回 false）
#[cfg(windows)]
pub fn flash(hwnd: windows::Win32::Foundation::HWND) -> bool {
    imp::flash_taskbar(hwnd)
}

/// 停止任务栏闪烁（窗口切回前台时兜底）
#[cfg(windows)]
pub fn stop_flash(hwnd: windows::Win32::Foundation::HWND) {
    imp::stop_flash(hwnd);
}

#[cfg(not(windows))]
pub fn flash(_hwnd: ()) -> bool {
    false
}

#[cfg(not(windows))]
pub fn stop_flash(_hwnd: ()) {}

#[cfg(windows)]
mod imp {
    use std::sync::Once;
    use tauri_winrt_notification::{Duration, Toast};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FlashWindowEx, GetForegroundWindow, FLASHWINFO, FLASHW_ALL, FLASHW_STOP,
        FLASHW_TIMERNOFG,
    };

    const APP_ID: &str = "com.coloop.app";
    const DISPLAY_NAME: &str = "CoLoop";

    static REGISTER_ONCE: Once = Once::new();

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 在 HKCU 登记 AUMID（DisplayName / IconUri / ShowInSettings），只需成功执行一次
    fn ensure_registered() {
        REGISTER_ONCE.call_once(|| unsafe {
            let subkey = wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}"));
            let mut hkey = HKEY::default();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            );
            if rc != ERROR_SUCCESS {
                return;
            }
            let set_sz = |name: &str, value: &str| {
                let n = wide(name);
                let v = wide(value);
                let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
                let _ = RegSetValueExW(hkey, PCWSTR(n.as_ptr()), Some(0), REG_SZ, Some(bytes));
            };
            set_sz("DisplayName", DISPLAY_NAME);
            let icon = std::env::current_exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            if !icon.is_empty() {
                set_sz("IconUri", &icon);
            }
            let n = wide("ShowInSettings");
            let on: u32 = 1;
            let bytes = std::slice::from_raw_parts(&on as *const u32 as *const u8, 4);
            let _ = RegSetValueExW(hkey, PCWSTR(n.as_ptr()), Some(0), REG_DWORD, Some(bytes));
            let _ = RegCloseKey(hkey);
        });
    }

    /// 主窗口不在前台时闪烁任务栏按钮；FLASHW_TIMERNOFG 会持续闪烁直到窗口回到前台。
    /// 返回 true 表示已发起闪烁，false 表示窗口已经在前台（无需闪）。
    pub fn flash_taskbar(hwnd: HWND) -> bool {
        unsafe {
            if GetForegroundWindow() == hwnd {
                return false;
            }
            let info = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
                uCount: 0,
                dwTimeout: 0,
            };
            let _ = FlashWindowEx(&info);
            true
        }
    }

    pub fn stop_flash(hwnd: HWND) {
        unsafe {
            let info = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_STOP,
                uCount: 0,
                dwTimeout: 0,
            };
            let _ = FlashWindowEx(&info);
        }
    }

    pub fn show(title: &str, body: &str) {
        ensure_registered();
        let _ = Toast::new(APP_ID)
            .title(title)
            .text1("")
            .text2(body)
            .duration(Duration::Short)
            .show();
    }
}