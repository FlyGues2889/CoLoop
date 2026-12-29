use super::probe::{is_coloop_process, kill_process_tree, list_processes, process_matches_agent};
use super::types::{ProcessEntry, ProcessRestartReport};
use crate::agent::AgentId;
use std::collections::HashSet;
use std::time::Duration;
pub fn restart_processes(agent: AgentId) -> Result<ProcessRestartReport, String> {
    let display = agent.display().to_string();
    #[cfg(not(windows))]
    {
        return Ok(ProcessRestartReport {
            agent: agent.id().to_string(),
            display,
            matched: vec![],
            killed: vec![],
            failed: vec![],
            note: "当前系统不支持自动结束进程".to_string(),
        });
    }
    #[cfg(windows)]
    {
        let self_pid = std::process::id();
        let matched: Vec<ProcessEntry> = list_processes()?
            .into_iter()
            .filter(|p| {
                p.pid != self_pid
                    && !is_coloop_process(&p.name)
                    && process_matches_agent(&agent, &p.name, &p.command_line)
            })
            .collect();
        let label = |p: &ProcessEntry| format!("{} ({})", p.name, p.pid);
        if matched.is_empty() {
            return Ok(ProcessRestartReport {
                agent: agent.id().to_string(),
                display,
                matched: vec![],
                killed: vec![],
                failed: vec![],
                note: "没有发现需要结束的相关进程".to_string(),
            });
        }
        for p in &matched {
            kill_process_tree(p.pid);
        }
        std::thread::sleep(Duration::from_millis(180));
        let survivors: Option<HashSet<u32>> = list_processes()
            .ok()
            .map(|list| list.into_iter().map(|p| p.pid).collect());
        let killed: Vec<String> = matched
            .iter()
            .filter(|p| match &survivors {
                Some(ids) => !ids.contains(&p.pid),
                None => true,
            })
            .map(label)
            .collect();
        let failed: Vec<String> = matched
            .iter()
            .filter(|p| match &survivors {
                Some(ids) => ids.contains(&p.pid),
                None => false,
            })
            .map(label)
            .collect();
        let note = if survivors.is_none() {
            format!(
                "已尝试结束 {} 个相关进程，但未能复核结果，请刷新状态确认",
                matched.len()
            )
        } else if failed.is_empty() {
            format!("已结束 {} 个相关进程", killed.len())
        } else if killed.is_empty() {
            format!("{} 个相关进程未能结束，可能需要管理员权限", failed.len())
        } else {
            format!(
                "已结束 {} 个相关进程，{} 个未能结束（可能需要管理员权限）",
                killed.len(),
                failed.len()
            )
        };
        Ok(ProcessRestartReport {
            agent: agent.id().to_string(),
            display,
            matched: matched.iter().map(label).collect(),
            killed,
            failed,
            note,
        })
    }
}
