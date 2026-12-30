use super::acceptance::{pick_helper_agent, run_helper_prompt};
use crate::*;
pub(crate) fn gate_config_get(root: String) -> crate::gate::GateConfig {
    crate::gate::load_config(&clean_dir(&root))
}

pub(crate) fn gate_config_save(
    root: String,
    config: crate::gate::GateConfig,
) -> Result<crate::gate::GateConfig, String> {
    crate::gate::save_config(&clean_dir(&root), &config)
}

/// 在任务 worktree 里执行已配置的 lint / test 命令，结果存进任务元数据
pub(crate) async fn task_run_gates(root: String, id: String) -> Result<serde_json::Value, String> {
    let root_p = clean_dir(&root);
    tokio::task::spawn_blocking(move || {
        let t = task::get_task(&root_p, &id).ok_or_else(|| format!("任务不存在：{id}"))?;
        if t.status == "running" {
            return Err("任务正在执行中，等它结束再运行测试".to_string());
        }
        let cfg = crate::gate::load_config(&root_p);
        if !cfg.is_configured() {
            return Err("还没有配置测试 / 检查命令，请先配置后再运行".to_string());
        }
        let cwd = t
            .worktree
            .as_ref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| root_p.clone());
        let branch = t.branch.clone().unwrap_or_default();
        let head = if branch.is_empty() {
            None
        } else {
            crate::gate::rev_parse(&root_p, &branch)
        }
        .or_else(|| crate::gate::rev_parse(&root_p, "HEAD"))
        .unwrap_or_default();
        let res = crate::gate::run_gates(&cwd, &cfg, &head);
        let meta = taskmeta::update(&root_p, &id, |m| m.gate_result = Some(res))?;
        Ok(taskmeta::enrich_task_with(&t, &meta, None, false))
    })
    .await
    .map_err(|e| format!("运行测试失败：{e}"))?
}

/// 读取项目中启用无人值守模式的任务 id 列表
pub(crate) fn task_unattended_list(root: String) -> Vec<String> {
    load_unattended(&clean_dir(&root))
}

/// 设置任务是否启用无人值守模式（默认允许所有操作、不询问，直到任务完成）
pub(crate) fn task_unattended_set(
    root: String,
    id: String,
    on: bool,
) -> Result<Vec<String>, String> {
    let root_p = clean_dir(&root);
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err("任务 id 不能为空".to_string());
    }
    let _guard = UNATTENDED_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = load_unattended(&root_p);
    if on {
        if !ids.iter().any(|x| x == &id) {
            ids.push(id);
        }
    } else {
        ids.retain(|x| x != &id);
    }
    save_unattended(&root_p, &ids)?;
    Ok(ids)
}

pub(crate) fn fallback_gate_config(root: &Path) -> crate::gate::GateConfig {
    let mut cfg = crate::gate::GateConfig::default();
    let pm = if root.join("pnpm-lock.yaml").exists() {
        "pnpm"
    } else if root.join("yarn.lock").exists() {
        "yarn"
    } else if root.join("bun.lockb").exists() || root.join("bun.lock").exists() {
        "bun"
    } else {
        "npm"
    };
    if let Ok(text) = std::fs::read_to_string(root.join("package.json"))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(scripts) = v.get("scripts").and_then(|s| s.as_object())
    {
        for key in ["lint", "check", "typecheck", "format:check"] {
            if scripts.contains_key(key) {
                cfg.lint_command = format!("{pm} run {key}");
                break;
            }
        }
        for key in ["test", "test:unit", "test:ci"] {
            if scripts.contains_key(key) {
                cfg.test_command = format!("{pm} run {key}");
                break;
            }
        }
    }
    if root.join("Cargo.toml").exists() {
        if cfg.test_command.trim().is_empty() {
            cfg.test_command = "cargo test".to_string();
        }
        if cfg.lint_command.trim().is_empty() {
            cfg.lint_command = "cargo clippy --all-targets -- -D warnings".to_string();
        }
    }
    if cfg.test_command.trim().is_empty()
        && (root.join("pyproject.toml").exists()
            || root.join("pytest.ini").exists()
            || root.join("tests").is_dir())
    {
        cfg.test_command = "pytest".to_string();
        if cfg.lint_command.trim().is_empty() && root.join("pyproject.toml").exists() {
            cfg.lint_command = "ruff check .".to_string();
        }
    }
    if cfg.test_command.trim().is_empty() && root.join("go.mod").exists() {
        cfg.test_command = "go test ./...".to_string();
        if cfg.lint_command.trim().is_empty() {
            cfg.lint_command = "go vet ./...".to_string();
        }
    }
    cfg
}

/// 让 AI 根据项目结构生成分支验证命令（lint / test），默认用于门禁配置
pub(crate) async fn gate_config_generate(
    root: String,
    agent: Option<String>,
    task_id: Option<String>,
) -> Result<crate::gate::GateConfig, String> {
    let root_p = clean_dir(&root);
    let fallback = fallback_gate_config(&root_p);
    let mut desc = String::new();
    if let Ok(rd) = std::fs::read_dir(&root_p) {
        let mut names: Vec<String> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| !n.starts_with('.') && n != "node_modules" && n != "target")
            .collect();
        names.sort();
        names.truncate(24);
        desc.push_str(&format!("根目录文件：{}\n", names.join("、")));
    }
    if let Ok(text) = std::fs::read_to_string(root_p.join("package.json"))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(scripts) = v.get("scripts").and_then(|s| s.as_object())
    {
        let list: Vec<String> = scripts
            .iter()
            .map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or("")))
            .collect();
        desc.push_str(&format!("package.json scripts：{}\n", list.join("；")));
    }
    for f in [
        "Cargo.toml",
        "pyproject.toml",
        "Makefile",
        "go.mod",
        "pnpm-lock.yaml",
        "package-lock.json",
        "yarn.lock",
    ] {
        if root_p.join(f).exists() {
            desc.push_str(&format!("存在 {f}\n"));
        }
    }
    let preferred = agent.filter(|s| !s.trim().is_empty()).or_else(|| {
        task_id
            .and_then(|id| task::get_task(&root_p, &id))
            .map(|t| t.agent)
            .filter(|s| !s.trim().is_empty())
    });
    let mut cfg = crate::gate::GateConfig::default();
    if let Some(ag) = pick_helper_agent(&root_p, preferred.as_deref()) {
        let prompt = format!(
            "你是项目构建验证助手。根据下面的项目信息，推荐可直接在项目根目录执行的 lint 命令与 test 命令（只给单条命令，不要解释）。\n{}\n只输出一个 JSON 对象，例如 {{\"lint_command\":\"pnpm run lint\",\"test_command\":\"pnpm test\"}}；没有合适命令的字段填空字符串。不要输出其他文字。",
            desc
        );
        if let Ok(raw) = run_helper_prompt(&root_p, ag, &root_p, prompt, 60).await
            && let (Some(s), Some(e)) = (raw.find('{'), raw.rfind('}'))
            && e > s
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw[s..=e])
        {
            cfg.lint_command = v
                .get("lint_command")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            cfg.test_command = v
                .get("test_command")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }
    if cfg.lint_command.trim().is_empty() && cfg.test_command.trim().is_empty() {
        cfg = fallback;
    } else {
        if cfg.lint_command.trim().is_empty() {
            cfg.lint_command = fallback.lint_command.clone();
        }
        if cfg.test_command.trim().is_empty() {
            cfg.test_command = fallback.test_command.clone();
        }
    }
    Ok(cfg)
}
