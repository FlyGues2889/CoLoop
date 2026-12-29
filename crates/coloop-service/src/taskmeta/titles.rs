use super::models::{LEGACY_CATEGORIES, TaskMeta};
use coloop_core::task::Task;
/// 单行摘要：压缩空白后截取前 `max_chars` 个字符
pub fn goal_summary(goal: &str, max_chars: usize) -> String {
    let flat: String = goal.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max_chars {
        flat
    } else {
        format!("{}…", chars[..max_chars].iter().collect::<String>())
    }
}

pub fn is_legacy_category_title(title: &str) -> bool {
    LEGACY_CATEGORIES.contains(&title.trim())
}

/// 有效分类：优先取元数据里的 category；旧数据从 title 里识别预设分类
pub fn effective_category(task_title: &str, meta_category: &str) -> Option<String> {
    let c = meta_category.trim();
    if !c.is_empty() {
        return Some(c.to_string());
    }
    let t = task_title.trim();
    if LEGACY_CATEGORIES.contains(&t) {
        Some(if t == "增加功能" {
            "新增".to_string()
        } else {
            t.to_string()
        })
    } else {
        None
    }
}

/// 标题整理：空标题 / 仍是预设分类 / 「未命名任务」一律保留为空，展示时回退为「分类#ID」
pub fn clean_title(title: &str, _goal: &str, _category: &str) -> String {
    let t = title.trim();
    if t.is_empty() || t == "未命名任务" || LEGACY_CATEGORIES.contains(&t) {
        String::new()
    } else {
        t.to_string()
    }
}

/// 通知等场景用的展示标题（无元数据时用标题里携带的分类）
pub fn display_title(task: &Task) -> String {
    let title = clean_title(&task.title, &task.goal, "");
    if !title.is_empty() {
        return title;
    }
    let cat = effective_category(&task.title, "").unwrap_or_default();
    let cat = if cat.is_empty() {
        "任务".to_string()
    } else {
        cat
    };
    format!("{}#{}", cat, task.id)
}

/// 带分类元数据的展示标题：标题留空时显示「分类#ID」
pub fn display_title_with(task: &Task, meta: &TaskMeta) -> String {
    let title = clean_title(&task.title, &task.goal, "");
    if !title.is_empty() {
        return title;
    }
    let cat = effective_category(&task.title, &meta.category).unwrap_or_default();
    let cat = if cat.is_empty() {
        "任务".to_string()
    } else {
        cat
    };
    format!("{}#{}", cat, task.id)
}
