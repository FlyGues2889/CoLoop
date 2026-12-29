use crate::*;
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TaskRunOverrides {
    pub(crate) agent: Option<String>,
    pub(crate) model: Option<String>,
    #[serde(alias = "thought_config_id")]
    pub(crate) thought_config_id: Option<String>,
    #[serde(alias = "thought_level")]
    pub(crate) thought_level: Option<String>,
    /// 显式重设接力计划：传入非空成员列表即清空旧接力计划并从第 0 回合重新开始；
    /// 未传时保留任务原计划。
    #[serde(default)]
    pub(crate) relay_agents: Option<Vec<crate::collab::CollabMember>>,
}

/// 契约版本校验：任务绑定了契约时，契约必须已审批锁定且版本一致，否则拒绝派发 / 合并
pub(crate) fn contract_check(root: &Path, t: &Task) -> Result<(), String> {
    let Some(cid) = t
        .contract_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(());
    };
    let Some(c) = crate::contract::get(root, cid) else {
        return Err(format!(
            "任务绑定的契约不存在（{cid}），请重新对齐契约后再继续"
        ));
    };
    if !crate::contract::is_locked(&c) {
        return Err(format!("契约《{}》尚未审批锁定，不能派发绑定任务", c.title));
    }
    if t.contract_version != c.version {
        return Err(format!(
            "契约《{}》已升级到 v{}，本任务绑定 v{}，请重新对齐后再继续",
            c.title, c.version, t.contract_version
        ));
    }
    Ok(())
}
