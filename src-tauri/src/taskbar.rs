//! 任务栏状态中心（Windows 首期实现）。
//!
//! 渠道：
//! - 任务栏进度条：只要有任务运行中显示不确定进度（Indeterminate），结束后清除；
//! - 覆盖图标：窗口不在前台时按优先级显示 待确认 > 失败 > 完成 > 未读 的纯数字角标（统一 primary 底色）；
//! - 窗口标题：始终固定为 `CoLoop`（不随后台状态变化）；
//! - FlashWindowEx：新通知到达且后台时最多闪一轮，切回前台停止；状态刷新本身不弹 Toast、不闪烁。
//!
//! 所有状态由完整快照重新推导，高优先级状态不会覆盖或清空低优先级集合。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use tauri::image::Image;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Manager};

use crate::sysnotify;

/// 通知类别：与 Coloop 现有通知事件一一对应
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    /// 等待确认：权限 / 提问 / 额外范围 / 板块待审批
    Confirm,
    /// 任务执行失败
    Failed,
    /// 完成待审 / 关联任务完成
    Done,
    /// 其他普通通知
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BadgeKind {
    Confirm,
    Failed,
    Done,
    Unread,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rendered {
    badge: Option<(BadgeKind, u32)>,
    progress: bool,
    title: String,
}

impl Default for Rendered {
    fn default() -> Self {
        Self {
            badge: None,
            progress: false,
            title: "CoLoop".to_string(),
        }
    }
}

#[derive(Clone, Debug)]
struct UnreadNotice {
    tag: Option<String>,
}

#[derive(Default)]
struct Snapshot {
    running: BTreeSet<String>,
    confirm: BTreeSet<String>,
    unseen_failed: BTreeSet<String>,
    unseen_done: BTreeSet<String>,
    unread: BTreeMap<u64, UnreadNotice>,
    next_notice_id: u64,
    foreground: bool,
    flashing: bool,
}

impl Snapshot {
    fn new() -> Self {
        Self {
            foreground: true,
            ..Self::default()
        }
    }

    /// 由完整快照推导各渠道的展示值；纯函数，便于单元测试。
    fn compute(&self) -> Rendered {
        let badge = if self.foreground {
            None
        } else if !self.confirm.is_empty() {
            Some((BadgeKind::Confirm, self.confirm.len() as u32))
        } else if !self.unseen_failed.is_empty() {
            Some((BadgeKind::Failed, self.unseen_failed.len() as u32))
        } else if !self.unseen_done.is_empty() {
            Some((BadgeKind::Done, self.unseen_done.len() as u32))
        } else if !self.unread.is_empty() {
            Some((BadgeKind::Unread, self.unread.len() as u32))
        } else {
            None
        };
        // 超过 9 统一画 9+：作为同一渲染键，避免数量继续增长时重复刷图标
        let badge = badge.map(|(k, n)| (k, n.min(10)));

        Rendered {
            badge,
            progress: !self.running.is_empty(),
            // 任务栏标题保持固定，不再拼接后台状态摘要；状态由进度条与覆盖图标表达
            title: "CoLoop".to_string(),
        }
    }
}

pub struct TaskbarCenter {
    state: Mutex<Snapshot>,
    rendered: Mutex<Rendered>,
}

impl Default for TaskbarCenter {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskbarCenter {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(Snapshot::new()),
            rendered: Mutex::new(Rendered::default()),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, Snapshot> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_rendered(&self) -> std::sync::MutexGuard<'_, Rendered> {
        self.rendered.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 任务开始执行：进度条出现
    pub fn running_add(&self, app: &AppHandle, task_id: &str) {
        self.lock_state().running.insert(task_id.to_string());
        self.refresh(app);
    }

    /// 任务离开运行态（完成、失败、取消或收尾）：进度条按剩余运行数决定是否隐藏
    pub fn running_remove(&self, app: &AppHandle, task_id: &str) {
        self.lock_state().running.remove(task_id);
        self.refresh(app);
    }

    /// 进入等待确认（权限 / 提问 / 范围申请 / 板块待审批）
    pub fn confirm_add(&self, app: &AppHandle, source_id: &str) {
        self.lock_state().confirm.insert(source_id.to_string());
        self.refresh(app);
    }

    /// 等待确认已解决：移除来源与对应未读通知，回退到下一优先级
    pub fn confirm_remove(&self, app: &AppHandle, source_id: &str) {
        {
            let mut s = self.lock_state();
            s.confirm.remove(source_id);
            s.unread.retain(|_, n| n.tag.as_deref() != Some(source_id));
        }
        self.refresh(app);
    }

    /// 主窗口前后台切换：切回前台清空未读类状态并停止闪烁；confirm/running 保留
    pub fn set_foreground(&self, app: &AppHandle, foreground: bool) {
        {
            let mut s = self.lock_state();
            if s.foreground == foreground {
                // 已经是该状态时仍可兜底清一次闪烁，避免漏停
                if foreground {
                    s.flashing = false;
                }
            } else {
                s.foreground = foreground;
                if foreground {
                    s.unread.clear();
                    s.unseen_failed.clear();
                    s.unseen_done.clear();
                    s.flashing = false;
                }
            }
        }
        if foreground
            && let Some(win) = app.get_webview_window("main")
            && let Ok(hwnd) = win.hwnd()
        {
            sysnotify::stop_flash(hwnd);
        }
        self.refresh(app);
    }

    /// 统一通知入口：弹 Toast（照旧），后台时记录未读/分类状态并按需闪一轮任务栏。
    /// 必须保证先更新来源状态（confirm_add 等）再调用本函数，避免角标滞后。
    pub fn notify(
        &self,
        app: &AppHandle,
        kind: NoticeKind,
        tag: Option<&str>,
        title: &str,
        body: &str,
    ) {
        let should_flash = {
            let mut s = self.lock_state();
            let id = s.next_notice_id;
            s.next_notice_id = s.next_notice_id.wrapping_add(1);
            let tag_s = tag.map(|t| t.to_string());
            s.unread.insert(id, UnreadNotice { tag: tag_s.clone() });
            if !s.foreground {
                let key = tag_s.unwrap_or_else(|| format!("#{id}"));
                match kind {
                    NoticeKind::Confirm => {
                        s.confirm.insert(key);
                    }
                    NoticeKind::Failed => {
                        s.unseen_failed.insert(key);
                    }
                    NoticeKind::Done => {
                        s.unseen_done.insert(key);
                    }
                    NoticeKind::Info => {}
                }
            }
            if !s.foreground && kind != NoticeKind::Info && !s.flashing {
                s.flashing = true;
                true
            } else {
                false
            }
        };

        // Toast 行为与原来保持一致：无论前后台都弹
        #[cfg(windows)]
        sysnotify::show_toast(kind, title, body);
        #[cfg(not(windows))]
        sysnotify::show_plugin(app, title, body);

        if should_flash {
            if let Some(win) = app.get_webview_window("main") {
                if let Ok(hwnd) = win.hwnd() {
                    let flashed = sysnotify::flash(hwnd);
                    if !flashed {
                        // 实际已在前台（焦点事件可能尚未投递）：按已读处理，避免残留未读
                        let mut s = self.lock_state();
                        s.foreground = true;
                        s.flashing = false;
                        s.unread.clear();
                        s.unseen_failed.clear();
                        s.unseen_done.clear();
                    }
                } else {
                    self.lock_state().flashing = false;
                }
            } else {
                self.lock_state().flashing = false;
            }
        }
        self.refresh(app);
    }

    /// 将快照差异同步到窗口：只改变化的渠道，状态刷新不触发 Toast / 闪烁。
    /// 注意：调用窗口 API 期间不持有任何任务栏锁，避免后台线程等主线程、
    /// 主线程又在窗口事件里等锁造成死锁。
    pub fn refresh(&self, app: &AppHandle) {
        let Some(win) = app.get_webview_window("main") else {
            return;
        };
        let desired = { self.lock_state().compute() };
        let prev = { self.lock_rendered().clone() };
        let mut applied = prev.clone();

        if prev.progress != desired.progress {
            let state = ProgressBarState {
                status: Some(if desired.progress {
                    ProgressBarStatus::Indeterminate
                } else {
                    ProgressBarStatus::None
                }),
                progress: None,
            };
            if win.set_progress_bar(state).is_ok() {
                applied.progress = desired.progress;
            }
        }

        if prev.title != desired.title && win.set_title(&desired.title).is_ok() {
            applied.title = desired.title.clone();
        }

        #[cfg(target_os = "windows")]
        if prev.badge != desired.badge {
            let ok = match desired.badge {
                Some((kind, count)) => win
                    .set_overlay_icon(Some(render_badge(kind, count)))
                    .is_ok(),
                None => win.set_overlay_icon(None).is_ok(),
            };
            if ok {
                applied.badge = desired.badge;
            }
        }

        let mut last = self.lock_rendered();
        // 只写回本次实际变更过的字段，避免覆盖其他线程刚更新的渠道
        if applied.progress != prev.progress {
            last.progress = applied.progress;
        }
        if applied.title != prev.title {
            last.title = applied.title;
        }
        #[cfg(target_os = "windows")]
        if applied.badge != prev.badge {
            last.badge = applied.badge;
        }
    }
}

// ---------------- 角标绘制 ----------------

const BADGE_SIZE: u32 = 32;

/// 主题 primary（m3e-theme seed #3f6e91 生成的 light 方案 primary #356385）。
/// 所有通知类别统一使用同一底色，不再按类别区分颜色。
const PRIMARY_RGB: (u8, u8, u8) = (53, 99, 133);
const ON_PRIMARY_RGB: (u8, u8, u8) = (255, 255, 255);

fn put_px(buf: &mut [u8], x: i32, y: i32, rgb: (u8, u8, u8)) {
    if x < 0 || y < 0 || x >= BADGE_SIZE as i32 || y >= BADGE_SIZE as i32 {
        return;
    }
    let i = ((y as u32 * BADGE_SIZE + x as u32) * 4) as usize;
    buf[i] = rgb.0;
    buf[i + 1] = rgb.1;
    buf[i + 2] = rgb.2;
    buf[i + 3] = 255;
}

/// 覆盖图标字号（像素）：单字符 26，「9+」用 20 免得撑出圆面。
const BADGE_FONT_SINGLE: i32 = 26;
const BADGE_FONT_MULTI: i32 = 20;
/// 排版用临时画布边长：先 2× 超采样渲染，再按墨迹包围盒裁剪并降采样回 32px 角标尺度
const INK_CANVAS: u32 = 128;
/// 字形超采样倍数：GDI 直接 32px 渲染时曲线边缘仍偏硬，放大 2 倍画完再盒式滤波降采样
const INK_SUPERSAMPLE: u32 = 2;

/// 一张字形墨迹：宽高 + 逐像素白色覆盖度（0–255），已裁到实际墨迹范围
struct Ink {
    width: u32,
    height: u32,
    coverage: Vec<u8>,
}

/// 3×5 点阵：数字与加号（仅作无 GDI 环境的兜底）
fn glyph_rows(ch: char) -> Option<[u8; 5]> {
    Some(match ch {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
        _ => return None,
    })
}

fn draw_char(buf: &mut [u8], ch: char, x0: i32, y0: i32, scale: i32) {
    let Some(rows) = glyph_rows(ch) else {
        return;
    };
    for (ry, bits) in rows.iter().enumerate() {
        for cx in 0..3 {
            if bits & (1 << (2 - cx)) != 0 {
                for sy in 0..scale {
                    for sx in 0..scale {
                        put_px(
                            buf,
                            x0 + cx * scale + sx,
                            y0 + ry as i32 * scale + sy,
                            ON_PRIMARY_RGB,
                        );
                    }
                }
            }
        }
    }
}

/// 用系统 Segoe UI Semibold 灰度抗锯齿栅格化角标文字，返回裁剪后的墨迹覆盖度。
/// 失败（无字体 / GDI 调用失败）时返回 None，由调用方退回点阵兜底。
#[cfg(target_os = "windows")]
fn rasterize_ink(label: &str, font_height: i32) -> Option<Ink> {
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::w;

    unsafe {
        let dc = CreateCompatibleDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: INK_CANVAS as i32,
                biHeight: -(INK_CANVAS as i32), // 负数 = 自上而下，方便按行读取
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = match CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) if !bits.is_null() => b,
            _ => {
                let _ = DeleteDC(dc);
                return None;
            }
        };
        std::ptr::write_bytes(bits as *mut u8, 0, (INK_CANVAS * INK_CANVAS * 4) as usize);
        let old_bmp = SelectObject(dc, bmp.into());
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, COLORREF(0x00FF_FFFF));

        let font = CreateFontW(
            -font_height,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Segoe UI"),
        );
        let old_font = SelectObject(dc, font.into());
        let mut wide: Vec<u16> = label.encode_utf16().collect();
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: INK_CANVAS as i32,
            bottom: INK_CANVAS as i32,
        };
        DrawTextW(
            dc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // 读回灰度覆盖度（黑底白字，R=G=B=覆盖度），并求墨迹包围盒
        let pixels =
            std::slice::from_raw_parts(bits as *const u32, (INK_CANVAS * INK_CANVAS) as usize);
        let cov_at =
            |x: u32, y: u32| -> u8 { ((pixels[(y * INK_CANVAS + x) as usize] >> 16) & 0xFF) as u8 };
        let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
        let (mut max_x, mut max_y) = (0u32, 0u32);
        let mut any = false;
        for y in 0..INK_CANVAS {
            for x in 0..INK_CANVAS {
                if cov_at(x, y) > 0 {
                    any = true;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let ink = if any {
            let (ss, w, h) = (
                INK_SUPERSAMPLE,
                (max_x - min_x + 1) / INK_SUPERSAMPLE,
                (max_y - min_y + 1) / INK_SUPERSAMPLE,
            );
            let mut coverage = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                for x in 0..w {
                    let mut sum = 0u32;
                    for sy in 0..ss {
                        for sx in 0..ss {
                            sum += cov_at(min_x + x * ss + sx, min_y + y * ss + sy) as u32;
                        }
                    }
                    coverage.push(((sum + (ss * ss) / 2) / (ss * ss)) as u8);
                }
            }
            Some(Ink {
                width: w,
                height: h,
                coverage,
            })
        } else {
            None
        };

        SelectObject(dc, old_font);
        let _ = DeleteObject(font.into());
        SelectObject(dc, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ink
    }
}

/// 按标签长度选字号后栅格化；非 Windows 平台没有任务栏覆盖图标，始终走点阵兜底。
fn label_ink(label: &str) -> Option<Ink> {
    #[cfg(target_os = "windows")]
    {
        let font_height = if label.chars().count() == 1 {
            BADGE_FONT_SINGLE
        } else {
            BADGE_FONT_MULTI
        };
        rasterize_ink(label, font_height * INK_SUPERSAMPLE as i32)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = label;
        None
    }
}

/// 把白色墨迹按覆盖度混到 primary 圆底上：圆内颜色平滑过渡，alpha 仍保持 255，
/// 不涉及半透明像素，避免 Windows 图标对直通/预乘 alpha 的差异。
fn blend_ink(buf: &mut [u8], ink: &Ink) {
    let s = BADGE_SIZE as i32;
    let x0 = (s - ink.width as i32) / 2;
    let y0 = (s - ink.height as i32) / 2;
    let primary = [PRIMARY_RGB.0, PRIMARY_RGB.1, PRIMARY_RGB.2];
    for y in 0..ink.height {
        for x in 0..ink.width {
            let cov = ink.coverage[(y * ink.width + x) as usize] as u32;
            if cov == 0 {
                continue;
            }
            let (px, py) = (x0 + x as i32, y0 + y as i32);
            if px < 0 || py < 0 || px >= s || py >= s {
                continue;
            }
            let i = ((py as u32 * BADGE_SIZE + px as u32) * 4) as usize;
            if buf[i + 3] == 0 {
                continue; // 圆外不落墨
            }
            for c in 0..3 {
                let base = primary[c] as u32;
                buf[i + c] = ((base * (255 - cov) + 255 * cov + 127) / 255) as u8;
            }
        }
    }
}

fn badge_label(count: u32) -> String {
    if count >= 10 {
        "9+".to_string()
    } else {
        count.max(1).to_string()
    }
}

/// 生成覆盖图标：primary 实心圆底 + 居中白色纯数字（1–9 或 9+），无描边、无状态符号。
/// 数字优先用系统 Segoe UI Semibold 抗锯齿栅格化；仅当取不到 GDI 字形时才退回 3×5 点阵。
fn render_badge(_kind: BadgeKind, count: u32) -> Image<'static> {
    let s = BADGE_SIZE as i32;
    let mut buf = vec![0u8; (BADGE_SIZE * BADGE_SIZE * 4) as usize];
    let c = s as f32 / 2.0;
    let radius = c - 0.4;
    for y in 0..s {
        for x in 0..s {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            if (dx * dx + dy * dy).sqrt() <= radius {
                put_px(&mut buf, x, y, PRIMARY_RGB);
            }
        }
    }

    let label = badge_label(count);
    if let Some(ink) = label_ink(&label) {
        blend_ink(&mut buf, &ink);
    } else {
        let chars: Vec<char> = label.chars().collect();
        if chars.len() == 1 {
            // 兜底：3×5 点阵放大 4 倍 → 12×20，居中
            draw_char(&mut buf, chars[0], (s - 12) / 2, (s - 20) / 2, 4);
        } else {
            // 兜底：9+ 两字符按 3 倍缩放（3×5 → 9×15），间距 3，整体居中
            let width = 9 * chars.len() as i32 + 3 * (chars.len() as i32 - 1);
            let mut x = (s - width) / 2;
            let y = (s - 15) / 2;
            for ch in chars {
                draw_char(&mut buf, ch, x, y, 3);
                x += 12;
            }
        }
    }
    Image::new_owned(buf, BADGE_SIZE, BADGE_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(foreground: bool) -> Snapshot {
        let mut s = Snapshot::new();
        s.foreground = foreground;
        s
    }

    #[test]
    fn priority_and_fallback_keep_lower_states() {
        let mut s = snap(false);
        s.confirm.insert("a".into());
        s.confirm.insert("b".into());
        s.unseen_failed.insert("f1".into());
        s.unseen_done.insert("d1".into());
        s.running.insert("r1".into());
        s.unread.insert(
            1,
            UnreadNotice {
                tag: Some("a".into()),
            },
        );

        let r = s.compute();
        assert_eq!(r.badge, Some((BadgeKind::Confirm, 2)));
        assert!(r.progress);
        assert_eq!(r.title, "CoLoop");

        // 清空确认后回退到失败，低优先级状态没有丢；标题始终保持 CoLoop
        s.confirm.clear();
        let r = s.compute();
        assert_eq!(r.badge, Some((BadgeKind::Failed, 1)));
        assert_eq!(r.title, "CoLoop");

        s.unseen_failed.clear();
        assert_eq!(s.compute().badge, Some((BadgeKind::Done, 1)));
        s.unseen_done.clear();
        s.unread.clear();
        assert_eq!(s.compute().badge, None);
        assert!(s.compute().progress);
    }

    #[test]
    fn foreground_clears_attention_but_keeps_running_progress() {
        let mut s = snap(true);
        s.confirm.insert("a".into());
        s.unseen_failed.insert("f1".into());
        s.unread.insert(
            1,
            UnreadNotice {
                tag: Some("f1".into()),
            },
        );
        s.running.insert("r1".into());
        let r = s.compute();
        assert_eq!(r.badge, None);
        assert_eq!(r.title, "CoLoop");
        assert!(r.progress);
    }

    #[test]
    fn badge_count_caps_at_ten_for_9_plus() {
        let mut s = snap(false);
        for i in 0..12 {
            s.unseen_failed.insert(format!("f{i}"));
        }
        assert_eq!(s.compute().badge, Some((BadgeKind::Failed, 10)));
        assert_eq!(badge_label(12), "9+");
        assert_eq!(badge_label(9), "9");
        assert_eq!(badge_label(0), "1");
    }

    #[test]
    fn render_badge_produces_valid_rgba() {
        for kind in [
            BadgeKind::Confirm,
            BadgeKind::Failed,
            BadgeKind::Done,
            BadgeKind::Unread,
        ] {
            for count in [1u32, 9, 10, 42] {
                let img = render_badge(kind, count);
                assert_eq!(img.width(), BADGE_SIZE);
                assert_eq!(img.height(), BADGE_SIZE);
                assert_eq!(img.rgba().len(), (BADGE_SIZE * BADGE_SIZE * 4) as usize);
            }
        }
    }

    #[test]
    fn badge_uses_unified_primary_background_without_border() {
        let pixel = |img: &Image<'_>, x: u32, y: u32| {
            let i = ((y * BADGE_SIZE + x) * 4) as usize;
            let b = img.rgba();
            (b[i], b[i + 1], b[i + 2], b[i + 3])
        };
        // 不同通知类别渲染结果完全一致；圆内靠边缘处也是 primary 底色，不再有白色描边
        let confirm = render_badge(BadgeKind::Confirm, 5);
        let failed = render_badge(BadgeKind::Failed, 5);
        let done = render_badge(BadgeKind::Done, 5);
        let unread = render_badge(BadgeKind::Unread, 5);
        assert_eq!(confirm.rgba(), failed.rgba());
        assert_eq!(confirm.rgba(), done.rgba());
        assert_eq!(confirm.rgba(), unread.rgba());

        let primary = (PRIMARY_RGB.0, PRIMARY_RGB.1, PRIMARY_RGB.2, 255);
        // 顶部靠边像素（旧的白色描边区域）现在应为 primary
        assert_eq!(pixel(&confirm, 16, 3), primary);
        // 圆外保持透明
        assert_eq!(pixel(&confirm, 0, 0).3, 0);
        // 圆内存在接近白色的数字笔画
        let brightest = confirm
            .rgba()
            .chunks_exact(4)
            .filter(|p| p[3] == 255)
            .map(|p| p[0])
            .max()
            .unwrap_or(0);
        assert!(brightest >= 250, "badge digit should contain white pixels");
    }

    #[test]
    fn badge_digit_is_centered_within_one_pixel() {
        let primary = (PRIMARY_RGB.0, PRIMARY_RGB.1, PRIMARY_RGB.2);
        for count in [1u32, 8, 10] {
            let img = render_badge(BadgeKind::Confirm, count);
            let rgba = img.rgba();
            let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
            let (mut max_x, mut max_y) = (0u32, 0u32);
            for y in 0..BADGE_SIZE {
                for x in 0..BADGE_SIZE {
                    let i = ((y * BADGE_SIZE + x) * 4) as usize;
                    let p = (rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]);
                    if p.3 == 255 && (p.0, p.1, p.2) != primary {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            assert!(min_x != u32::MAX, "badge {count} has no ink");
            let cx2 = (min_x + max_x + 1) as f32;
            let cy2 = (min_y + max_y + 1) as f32;
            assert!(
                (cx2 - BADGE_SIZE as f32).abs() <= 2.0,
                "badge {count} horizontally off-center: {min_x}..{max_x}"
            );
            assert!(
                (cy2 - BADGE_SIZE as f32).abs() <= 2.0,
                "badge {count} vertically off-center: {min_y}..{max_y}"
            );
            // 墨迹必须落在圆内，不能顶到透明区域
            let i = ((min_y * BADGE_SIZE + min_x) * 4) as usize;
            assert_eq!(rgba[i + 3], 255);
        }
    }

    /// 仅 Windows GDI 路径会做灰度抗锯齿：边缘应存在中间灰阶，而不是 0/255 的硬像素块。
    #[cfg(target_os = "windows")]
    #[test]
    fn badge_digit_edges_are_anti_aliased() {
        let img = render_badge(BadgeKind::Confirm, 1);
        let rgba = img.rgba();
        let blended = rgba
            .chunks_exact(4)
            .filter(|p| p[3] == 255 && p[0] > PRIMARY_RGB.0 && p[0] < 250)
            .count();
        assert!(
            blended > 4,
            "expected anti-aliased edge pixels, got {blended}"
        );
    }
}
