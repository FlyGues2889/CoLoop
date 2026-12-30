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

/// 只弹系统 Toast，不操作任务栏（前后台判断与去重交给 taskbar 模块）。
/// `kind` 决定通知卡片左侧的分类图标；应用身份图标始终是 CoLoop 主图标。
#[cfg(windows)]
pub fn show_toast(kind: crate::taskbar::NoticeKind, title: &str, body: &str) {
    imp::show(kind, title, body);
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
    use std::path::{Path, PathBuf};
    use std::sync::{Once, OnceLock};
    use tauri_winrt_notification::{Duration, IconCrop, Toast};

    use crate::taskbar::NoticeKind;
    use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FLASHW_ALL, FLASHW_STOP, FLASHW_TIMERNOFG, FLASHWINFO, FlashWindowEx, GetForegroundWindow,
    };
    use windows::core::PCWSTR;

    const APP_ID: &str = "com.coloop.app";
    const DISPLAY_NAME: &str = "CoLoop";

    static REGISTER_ONCE: Once = Once::new();

    // ---- 通知图标资源 ----
    // 分类图标：波浪形圆角多边形轮廓（浅蓝填充 #f1f9fe + 淡描边）叠 Material Symbols
    // 主色 #356385 字形，预渲染为 128×128 PNG 并内嵌；
    // 运行时写入缓存目录供 Toast 以 appLogoOverride 引用。
    const ICON_CONFIRM: &[u8] = include_bytes!("../icons/notify/confirm.png");
    const ICON_FAILED: &[u8] = include_bytes!("../icons/notify/failed.png");
    const ICON_DONE: &[u8] = include_bytes!("../icons/notify/done.png");
    const ICON_INFO: &[u8] = include_bytes!("../icons/notify/info.png");
    // 兜底图标：分类图标写盘失败时退回应用主图标 PNG
    const APP_ICON_PNG: &[u8] = include_bytes!("../icons/128x128.png");
    // AUMID 注册表 IconUri：应用主图标 ICO（通知来源身份，不随分类变化）
    const APP_ICON_ICO: &[u8] = include_bytes!("../icons/icon.ico");

    static CONFIRM_ICON: OnceLock<Option<PathBuf>> = OnceLock::new();
    static FAILED_ICON: OnceLock<Option<PathBuf>> = OnceLock::new();
    static DONE_ICON: OnceLock<Option<PathBuf>> = OnceLock::new();
    static INFO_ICON: OnceLock<Option<PathBuf>> = OnceLock::new();
    static FALLBACK_ICON: OnceLock<Option<PathBuf>> = OnceLock::new();
    static APP_ICON_URI: OnceLock<Option<PathBuf>> = OnceLock::new();

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// AUMID 注册表的 IconUri 需要 file:/// URI（正斜杠，空格/非 ASCII 做百分号编码），
    /// 直接写 Windows 裸路径时 Win11 通知头可能解析不出应用图标。
    fn file_uri(path: &Path) -> String {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut out = String::from("file:///");
        let normalized = path.to_string_lossy().replace('\\', "/");
        for byte in normalized.trim_start_matches('/').bytes() {
            if byte.is_ascii_alphanumeric()
                || matches!(byte, b':' | b'/' | b'-' | b'.' | b'_' | b'~')
            {
                out.push(byte as char);
            } else {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0xF) as usize] as char);
            }
        }
        out
    }

    /// 图标落盘目录：与 tauri 的 app_cache_dir 同路径（%LOCALAPPDATA%\com.coloop.app）。
    /// Toast 展示期间必须能读到文件，所以不能放临时目录后删除。
    fn icon_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("com.coloop.app")
    }

    /// 把编译期内嵌的图标写到指定目录；内容未变化时跳过写入。
    /// 文件名带版本号，避免图标更换后通知中心里的旧通知串图或命中旧缓存。
    fn write_icon_to(dir: &Path, name: &str, bytes: &[u8]) -> Option<PathBuf> {
        std::fs::create_dir_all(dir).ok()?;
        let path = dir.join(name);
        if std::fs::read(&path)
            .map(|cur| cur == bytes)
            .unwrap_or(false)
        {
            return Some(path);
        }
        std::fs::write(&path, bytes).ok()?;
        Some(path)
    }

    fn write_icon(name: &str, bytes: &[u8]) -> Option<PathBuf> {
        write_icon_to(&icon_dir(), name, bytes)
    }

    /// 当前通知分类对应的左侧图标路径（首次调用时落盘并缓存）
    fn category_icon_path(kind: NoticeKind) -> Option<&'static Path> {
        let (cell, name, bytes) = match kind {
            NoticeKind::Confirm => (&CONFIRM_ICON, "notify-confirm-v1.png", ICON_CONFIRM),
            NoticeKind::Failed => (&FAILED_ICON, "notify-failed-v1.png", ICON_FAILED),
            NoticeKind::Done => (&DONE_ICON, "notify-done-v1.png", ICON_DONE),
            NoticeKind::Info => (&INFO_ICON, "notify-info-v1.png", ICON_INFO),
        };
        cell.get_or_init(|| write_icon(name, bytes)).as_deref()
    }

    /// 分类图标不可用时的兜底：应用主图标 PNG
    fn fallback_icon_path() -> Option<&'static Path> {
        FALLBACK_ICON
            .get_or_init(|| write_icon("notification-icon-v1.png", APP_ICON_PNG))
            .as_deref()
    }

    /// AUMID 注册表 IconUri：应用主图标 ICO（静态资源，与通知分类无关）
    fn app_icon_uri() -> Option<&'static Path> {
        APP_ICON_URI
            .get_or_init(|| write_icon("app-icon-v1.ico", APP_ICON_ICO))
            .as_deref()
    }

    /// 创建/更新开始菜单快捷方式并绑定 AUMID。
    /// Win11 通知头部的「应用名 + 小图标」由 AUMID 关联的开始菜单 .lnk 解析，
    /// 仅写 HKCU\Software\Classes\AppUserModelId 的 IconUri 不足以显示来源图标。
    /// COM 操作放在独立 STA 线程：避免改动 Tauri 主线程的 COM/WinRT 公寓状态；
    /// PROPVARIANT 字符串用 CoTaskMemAlloc + PropVariantClear，不能用栈内存（内部可能释放）。
    fn ensure_shortcut(icon: Option<&Path>) {
        use windows::Win32::Foundation::S_OK;
        use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
        use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemAlloc, CoUninitialize, IPersistFile,
        };
        use windows::Win32::System::Variant::VT_LPWSTR;
        use windows::Win32::UI::Shell::IShellLinkW;
        use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
        use windows::core::{GUID, Interface, PWSTR};

        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(appdata) = std::env::var_os("APPDATA") else {
            return;
        };
        let dir = PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let lnk = dir.join("CoLoop.lnk");
        let exe_w = wide(&exe.to_string_lossy());
        let work_dir = exe.parent().map(|p| wide(&p.to_string_lossy()));
        let icon_w = icon.map(|p| wide(&p.to_string_lossy()));
        let lnk_w = wide(&lnk.to_string_lossy());
        let appid_w = wide(APP_ID);

        let run = move || unsafe {
            // 只有 S_OK 表示本线程新建了 COM 公寓；S_FALSE / RPC_E_CHANGED_MODE 都不能反初始化
            let owns_com = CoInitializeEx(None, COINIT_APARTMENTTHREADED) == S_OK;
            let result = (|| -> windows::core::Result<()> {
                let clsid = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
                let link: IShellLinkW = CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(PCWSTR(exe_w.as_ptr()))?;
                if let Some(wd) = &work_dir {
                    let _ = link.SetWorkingDirectory(PCWSTR(wd.as_ptr()));
                }
                let icon_ptr = icon_w
                    .as_ref()
                    .map(|v| v.as_ptr())
                    .unwrap_or(exe_w.as_ptr());
                let _ = link.SetIconLocation(PCWSTR(icon_ptr), 0);
                let store: IPropertyStore = link.cast()?;
                let mut pv: PROPVARIANT = std::mem::zeroed();
                let bytes = appid_w.len() * std::mem::size_of::<u16>();
                let mem = CoTaskMemAlloc(bytes) as *mut u16;
                if mem.is_null() {
                    return Err(windows::core::Error::from(
                        windows::Win32::Foundation::E_OUTOFMEMORY,
                    ));
                }
                std::ptr::copy_nonoverlapping(appid_w.as_ptr(), mem, appid_w.len());
                {
                    let inner = &mut *pv.Anonymous.Anonymous;
                    inner.vt = VT_LPWSTR;
                    inner.Anonymous.pwszVal = PWSTR(mem);
                }
                let set_result = store.SetValue(&PKEY_AppUserModel_ID, &pv);
                // SetValue 按值复制 PROPVARIANT；无论成败都释放我们分配的 COM 字符串
                let _ = PropVariantClear(&mut pv);
                set_result?;
                store.Commit()?;
                let persist: IPersistFile = link.cast()?;
                persist.Save(PCWSTR(lnk_w.as_ptr()), true)?;
                Ok(())
            })();
            let _ = result;
            if owns_com {
                CoUninitialize();
            }
        };
        let _ = std::thread::Builder::new()
            .name("coloop-aumid-shortcut".into())
            .spawn(run)
            .map(|h| h.join());
    }

    /// 在 HKCU 登记 AUMID（DisplayName / IconUri / ShowInSettings），只需成功执行一次
    fn ensure_registered() {
        // 应用主图标写到缓存目录后再写注册表；写盘失败时回退 exe 路径
        let icon = app_icon_uri();
        let icon_path = icon
            .map(file_uri)
            .or_else(|| std::env::current_exe().ok().map(|p| file_uri(&p)))
            .unwrap_or_default();
        REGISTER_ONCE.call_once(move || unsafe {
            ensure_shortcut(icon);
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
            if !icon_path.is_empty() {
                set_sz("IconUri", &icon_path);
            }
            let n = wide("ShowInSettings");
            let on: u32 = 1;
            let bytes = std::slice::from_raw_parts(&on as *const u32 as *const u8, 4);
            let _ = RegSetValueExW(hkey, PCWSTR(n.as_ptr()), Some(0), REG_DWORD, Some(bytes));
            let _ = RegCloseKey(hkey);
            // 通知 Shell 刷新 AUMID / 快捷方式图标缓存，避免仍显示旧图标或空白
            windows::Win32::UI::Shell::SHChangeNotify(
                windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED,
                windows::Win32::UI::Shell::SHCNF_IDLIST
                    | windows::Win32::UI::Shell::SHCNF_FLUSHNOWAIT,
                None,
                None,
            );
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

    pub fn show(kind: NoticeKind, title: &str, body: &str) {
        ensure_registered();
        // 左侧大图（appLogoOverride）按分类显示 Material 图标；应用身份图标始终是
        // AUMID 的 IconUri（CoLoop 主图标），不随通知分类变化。
        // 分类图标取不到时退回主图标 PNG；再失败则照常弹窗、不带左侧图。
        let mut toast = Toast::new(APP_ID)
            .title(title)
            .text1("")
            .text2(body)
            .duration(Duration::Short);
        if let Some(icon) = category_icon_path(kind).or_else(fallback_icon_path) {
            toast = toast.icon(icon, IconCrop::Square, "");
        }
        let _ = toast.show();
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn wide_encodes_ascii_and_cjk_with_nul_terminator() {
            let empty = wide("");
            assert_eq!(empty, vec![0]);

            let text = wide("CoLoop 通知");
            assert_eq!(*text.last().unwrap(), 0);
            let decoded = String::from_utf16(&text[..text.len() - 1]).unwrap();
            assert_eq!(decoded, "CoLoop 通知");
        }

        #[test]
        fn file_uri_normalizes_separators_and_encodes_non_ascii_and_spaces() {
            let p = Path::new(r"C:\example\CoLoop App\图标 #1%.png");
            let uri = file_uri(p);
            assert!(
                uri.starts_with("file:///C:/example/CoLoop%20App/"),
                "got: {uri}"
            );
            assert!(uri.contains("%231%25.png"), "got: {uri}");
            assert!(!uri.contains('\\'));
            assert!(!uri.contains(' '));
        }

        #[test]
        fn write_icon_to_is_idempotent_and_overwrites_on_change() {
            let dir =
                std::env::temp_dir().join(format!("coloop-sysnotify-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);

            let p1 = write_icon_to(&dir, "demo.png", b"v1-bytes").unwrap();
            assert_eq!(std::fs::read(&p1).unwrap(), b"v1-bytes");

            // 内容相同时跳过重写并返回同一路径
            let p2 = write_icon_to(&dir, "demo.png", b"v1-bytes").unwrap();
            assert_eq!(p1, p2);

            // 内容变更时更新文件内容
            let p3 = write_icon_to(&dir, "demo.png", b"v2-updated").unwrap();
            assert_eq!(p3, p1);
            assert_eq!(std::fs::read(&p3).unwrap(), b"v2-updated");

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn embedded_notify_assets_have_valid_magic_headers() {
            const PNG_MAGIC: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            for bytes in [
                ICON_CONFIRM,
                ICON_FAILED,
                ICON_DONE,
                ICON_INFO,
                APP_ICON_PNG,
            ] {
                assert!(bytes.starts_with(PNG_MAGIC));
            }
            assert!(APP_ICON_ICO.starts_with(&[0x00, 0x00, 0x01, 0x00]));
        }
    }
}
