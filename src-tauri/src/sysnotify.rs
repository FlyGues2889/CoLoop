//! 系统通知。
//!
//! Windows 下不再走 tauri-plugin-notification：它在 `target\debug` / `target\release` 里运行时
//! 不会设置应用自己的 AppUserModelID，notify-rust 会退回 PowerShell 的 AUMID；Win11 对这类
//! 未登记的 AUMID 不弹横幅（show() 仍然返回 Ok），待审批等后台通知就会静默丢失。
//! 这里统一使用应用自己的 AUMID，并在首次发送前写入 `HKCU\Software\Classes\AppUserModelId`
//! 完成登记，开发运行和安装后都能正常弹出。
//!
//! Windows 下发送通知时，如果主窗口不在前台（最小化或被其它窗口挡住），同时闪烁任务栏上的
//! 应用图标，直到用户切回窗口；应用在前台时只弹通知，不打扰任务栏。

use tauri::AppHandle;

#[cfg(windows)]
pub fn show(app: &AppHandle, title: &str, body: &str) {
    emphasize_if_background(app);
    imp::show(title, body);
}

/// 应用在后台时强调任务栏图标
#[cfg(windows)]
fn emphasize_if_background(app: &AppHandle) {
    use tauri::Manager;
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let Ok(hwnd) = win.hwnd() else {
        return;
    };
    imp::flash_taskbar_if_background(hwnd);
}

#[cfg(not(windows))]
pub fn show(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    let _ = app.notification().builder().title(title).body(body).show();
}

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
        FlashWindowEx, GetForegroundWindow, FLASHWINFO, FLASHW_ALL, FLASHW_TIMERNOFG,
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

    /// 主窗口不在前台时闪烁任务栏按钮；FLASHW_TIMERNOFG 会持续闪烁直到窗口回到前台
    pub fn flash_taskbar_if_background(hwnd: HWND) {
        unsafe {
            if GetForegroundWindow() == hwnd {
                return;
            }
            let info = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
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