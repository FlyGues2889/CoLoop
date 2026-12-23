//! 任务栏状态中心（Windows 首期实现）。
//!
//! 渠道：
//! - 任务栏进度条：只要有任务运行中显示不确定进度（Indeterminate），结束后清除；
//! - 覆盖图标：窗口不在前台时按优先级显示 待确认 > 失败 > 完成 > 未读 的角标与数量；
//! - 窗口标题前缀：窗口不在前台时输出去重后的全量状态摘要（任务栏悬停 / Alt+Tab 可见）；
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

        let mut parts: Vec<String> = Vec::new();
        if !self.foreground {
            if !self.confirm.is_empty() {
                parts.push(format!("待确认 {}", self.confirm.len()));
            }
            if !self.unseen_failed.is_empty() {
                parts.push(format!("失败 {}", self.unseen_failed.len()));
            }
            if !self.unseen_done.is_empty() {
                parts.push(format!("完成 {}", self.unseen_done.len()));
            }
            if !self.unread.is_empty() {
                parts.push(format!("未读 {}", self.unread.len()));
            }
            if !self.running.is_empty() {
                parts.push(format!("运行中 {}", self.running.len()));
            }
        }
        let title = if parts.is_empty() {
            "CoLoop".to_string()
        } else {
            format!("CoLoop · {}", parts.join(" · "))
        };

        Rendered {
            badge,
            progress: !self.running.is_empty(),
            title,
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

    /// 任务开始执行：进度条出现，标题/状态摘要加「运行中」
    pub fn running_add(&self, app: &AppHandle, task_id: &str) {
        self.lock_state()
            .running
            .insert(task_id.to_string());
        self.refresh(app);
    }

    /// 任务离开运行态（完成、失败、取消或收尾）：进度条按剩余运行数决定是否隐藏
    pub fn running_remove(&self, app: &AppHandle, task_id: &str) {
        self.lock_state().running.remove(task_id);
        self.refresh(app);
    }

    /// 进入等待确认（权限 / 提问 / 范围申请 / 板块待审批）
    pub fn confirm_add(&self, app: &AppHandle, source_id: &str) {
        self.lock_state()
            .confirm
            .insert(source_id.to_string());
        self.refresh(app);
    }

    /// 等待确认已解决：移除来源与对应未读通知，回退到下一优先级
    pub fn confirm_remove(&self, app: &AppHandle, source_id: &str) {
        {
            let mut s = self.lock_state();
            s.confirm.remove(source_id);
            s.unread
                .retain(|_, n| n.tag.as_deref() != Some(source_id));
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
        if foreground {
            if let Some(win) = app.get_webview_window("main") {
                if let Ok(hwnd) = win.hwnd() {
                    sysnotify::stop_flash(hwnd);
                }
            }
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
        sysnotify::show_toast(title, body);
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

        if prev.title != desired.title {
            if win.set_title(&desired.title).is_ok() {
                applied.title = desired.title.clone();
            }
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
                applied.badge = desired.badge.clone();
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

fn badge_color(kind: BadgeKind) -> (u8, u8, u8) {
    match kind {
        BadgeKind::Confirm => (245, 158, 11), // 琥珀
        BadgeKind::Failed => (220, 38, 38),   // 红
        BadgeKind::Done => (22, 163, 74),     // 绿
        BadgeKind::Unread => (37, 99, 235),   // 蓝
    }
}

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

fn put_px_blend_white(buf: &mut [u8], x: i32, y: i32, alpha: f32) {
    if x < 0 || y < 0 || x >= BADGE_SIZE as i32 || y >= BADGE_SIZE as i32 {
        return;
    }
    let i = ((y as u32 * BADGE_SIZE + x as u32) * 4) as usize;
    let a = alpha.clamp(0.0, 1.0);
    buf[i] = (buf[i] as f32 * (1.0 - a) + 255.0 * a) as u8;
    buf[i + 1] = (buf[i + 1] as f32 * (1.0 - a) + 255.0 * a) as u8;
    buf[i + 2] = (buf[i + 2] as f32 * (1.0 - a) + 255.0 * a) as u8;
    buf[i + 3] = 255;
}

/// 在 [x0, x0+w) × [y0, y0+h) 区域用粗线段画符号
fn draw_segment(
    buf: &mut [u8],
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    thickness: f32,
) {
    let vx = bx - ax;
    let vy = by - ay;
    let len2 = (vx * vx + vy * vy).max(1e-6);
    for yy in 0..h {
        for xx in 0..w {
            let px = xx as f32 + 0.5;
            let py = yy as f32 + 0.5;
            let t = (((px - ax) * vx + (py - ay) * vy) / len2).clamp(0.0, 1.0);
            let dx = px - (ax + vx * t);
            let dy = py - (ay + vy * t);
            let d = (dx * dx + dy * dy).sqrt();
            if d <= thickness {
                put_px_blend_white(buf, x0 + xx, y0 + yy, (thickness + 0.7 - d).clamp(0.0, 1.0));
            }
        }
    }
}

fn draw_symbol(buf: &mut [u8], kind: BadgeKind, x0: i32, y0: i32, size: i32) {
    match kind {
        BadgeKind::Confirm => {
            // 感叹号
            let t = (size as f32 * 0.12).max(1.2);
            draw_segment(
                buf,
                x0,
                y0,
                size,
                size,
                size as f32 * 0.5,
                t,
                size as f32 * 0.5,
                size as f32 * 0.62,
                t,
            );
            draw_segment(
                buf,
                x0,
                y0,
                size,
                size,
                size as f32 * 0.5,
                size as f32 * 0.88,
                size as f32 * 0.5,
                size as f32 * 0.92,
                t,
            );
        }
        BadgeKind::Failed => {
            let pad = size as f32 * 0.12;
            let t = (size as f32 * 0.11).max(1.3);
            draw_segment(
                buf,
                x0,
                y0,
                size,
                size,
                pad,
                pad,
                size as f32 - pad,
                size as f32 - pad,
                t,
            );
            draw_segment(
                buf,
                x0,
                y0,
                size,
                size,
                size as f32 - pad,
                pad,
                pad,
                size as f32 - pad,
                t,
            );
        }
        BadgeKind::Done => {
            let t = (size as f32 * 0.12).max(1.3);
            draw_segment(
                buf,
                x0,
                y0,
                size,
                size,
                size as f32 * 0.12,
                size as f32 * 0.55,
                size as f32 * 0.4,
                size as f32 * 0.86,
                t,
            );
            draw_segment(
                buf,
                x0,
                y0,
                size,
                size,
                size as f32 * 0.4,
                size as f32 * 0.86,
                size as f32 * 0.9,
                size as f32 * 0.18,
                t,
            );
        }
        BadgeKind::Unread => {
            // 未读圆点
            let cx = x0 as f32 + size as f32 * 0.5;
            let cy = y0 as f32 + size as f32 * 0.5;
            let r = size as f32 * 0.32;
            for yy in 0..size {
                for xx in 0..size {
                    let dx = x0 as f32 + xx as f32 + 0.5 - cx;
                    let dy = y0 as f32 + yy as f32 + 0.5 - cy;
                    let d = (dx * dx + dy * dy).sqrt();
                    if d <= r {
                        put_px_blend_white(buf, x0 + xx, y0 + yy, (r + 0.6 - d).clamp(0.0, 1.0));
                    }
                }
            }
        }
    }
}

/// 3×5 点阵：数字与加号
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
                        put_px_blend_white(buf, x0 + cx * scale + sx, y0 + ry as i32 * scale + sy, 0.95);
                    }
                }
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

/// 生成覆盖图标：彩色圆底 + 白色描边 + 白色符号与数字（1–9 或 9+）
fn render_badge(kind: BadgeKind, count: u32) -> Image<'static> {
    let s = BADGE_SIZE as i32;
    let mut buf = vec![0u8; (BADGE_SIZE * BADGE_SIZE * 4) as usize];
    let color = badge_color(kind);
    let c = s as f32 / 2.0;
    let outer = c - 0.4;
    let inner = outer - 2.0;
    for y in 0..s {
        for x in 0..s {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            if d <= outer {
                let rgb = if d >= inner { (255, 255, 255) } else { color };
                put_px(&mut buf, x, y, rgb);
            }
        }
    }

    let label = badge_label(count);
    let chars: Vec<char> = label.chars().collect();
    if kind == BadgeKind::Unread && chars.len() == 1 && chars[0] == '1' {
        draw_symbol(&mut buf, kind, 8, 8, 16);
        return Image::new_owned(buf, BADGE_SIZE, BADGE_SIZE);
    }

    if chars.len() == 1 {
        // 符号 + 单数字（scale 3）
        draw_symbol(&mut buf, kind, 3, 10, 12);
        draw_char(&mut buf, chars[0], 17, 8, 3);
    } else {
        // 符号 + 两位（9+，scale 2）
        draw_symbol(&mut buf, kind, 1, 11, 11);
        draw_char(&mut buf, chars[0], 13, 11, 2);
        draw_char(&mut buf, chars[1], 21, 11, 2);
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
        s.unread.insert(1, UnreadNotice {
            tag: Some("a".into()),
        });

        let r = s.compute();
        assert_eq!(r.badge, Some((BadgeKind::Confirm, 2)));
        assert!(r.progress);
        assert_eq!(
            r.title,
            "CoLoop · 待确认 2 · 失败 1 · 完成 1 · 未读 1 · 运行中 1"
        );

        // 清空确认后回退到失败，低优先级状态没有丢
        s.confirm.clear();
        let r = s.compute();
        assert_eq!(r.badge, Some((BadgeKind::Failed, 1)));
        assert_eq!(r.title, "CoLoop · 失败 1 · 完成 1 · 未读 1 · 运行中 1");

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
        s.unread.insert(1, UnreadNotice {
            tag: Some("f1".into()),
        });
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
}