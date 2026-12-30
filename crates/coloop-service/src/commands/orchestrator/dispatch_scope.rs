use std::path::Path;

use crate::taskmeta;
use coloop_core::project::ProjectInfo;
use coloop_core::task::Task;

/// 计算派发沙箱范围：板块目录、冲突解决目录与已批准额外范围，并同步任务的板块字段。
pub(super) fn compute_scope_dirs(
    root_p: &Path,
    id: &str,
    t: &mut Task,
    inquiry: bool,
    allow_resolve: bool,
    info: &ProjectInfo,
) -> Result<(Vec<String>, Vec<String>, bool), String> {
    let mut chosen_ids: Vec<String> = Vec::new();
    let mut scope_dirs: Vec<String> = Vec::new();
    if !inquiry {
        let agent_mode = t.sector_mode == "agent";
        if agent_mode && !t.sector_approved {
            return Err("该任务由 Agent 决定板块：请先让 Agent 评估并审批后再开工".to_string());
        }
        chosen_ids = t.sectors.clone();
        if chosen_ids.is_empty()
            && let Some(s) = &t.sector
            && !s.trim().is_empty()
        {
            chosen_ids.push(s.clone());
        }
        for sid in &chosen_ids {
            let sec = info
                .sectors
                .iter()
                .find(|s| s.id == *sid)
                .ok_or_else(|| format!("板块不存在：{sid}（请重新选择板块）"))?;
            for d in sec.scope_dirs() {
                if !scope_dirs.contains(&d) {
                    scope_dirs.push(d);
                }
            }
        }
    }
    // 冲突解决会话：把冲突文件所在目录临时追加进沙箱范围（取父目录，根目录文件用 "."）
    let merge_state = if allow_resolve && !inquiry {
        taskmeta::get(root_p, id).merge_state
    } else {
        None
    };
    let in_resolve = merge_state.is_some();
    if let Some(ms) = &merge_state {
        for f in &ms.conflicts {
            let dir = match f.rsplit_once('/') {
                Some((d, _)) if !d.is_empty() => d.to_string(),
                _ => ".".to_string(),
            };
            if !scope_dirs.contains(&dir) {
                scope_dirs.push(dir);
            }
        }
    }
    // 任务此前经用户批准的额外修改范围：本次派发 / 继续会话一并生效
    if !inquiry {
        for extra in taskmeta::get(root_p, id).extra_scopes {
            if !extra.trim().is_empty()
                && !scope_dirs.iter().any(|x| x.eq_ignore_ascii_case(&extra))
            {
                scope_dirs.push(extra);
            }
        }
    }
    t.sectors = chosen_ids.clone();
    t.sector = chosen_ids.first().cloned();
    if inquiry {
        t.sector_mode = "fixed".to_string();
    }
    Ok((chosen_ids, scope_dirs, in_resolve))
}
