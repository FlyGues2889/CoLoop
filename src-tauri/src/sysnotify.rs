//! 系统通知。
//!
//! Windows 下不再走 tauri-plugin-notification：它在 `target\debug` / `target\release` 里运行时
//! 不会设置应用自己的 AppUserModelID，notify-rust 会退回 PowerShell 的 AUMID；Win11 对这类
//! 未登记的 AUMID 不弹横幅（show() 仍然返回 Ok），待审批等后台通知就会静默丢失。
//! 这里统一使用应用自己的 AUMID，并在首次发送前写入 `HKCU\Software\Classes\AppUserModelId`
//! 完成登记，开发运行和安装后都能正常弹出。

use tauri::AppHandle;

#[cfg(windows)]
pub fn show(app: &AppHandle, title: &str, body: &str) {
    let _ = app; // Windows 直接走 WinRT Toast，不依赖插件
    imp::show(title, body);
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
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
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