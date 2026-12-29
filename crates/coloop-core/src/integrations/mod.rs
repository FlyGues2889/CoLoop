//! 本机 MCP 与 Skill 的检测与复用：写入知识库指向、复制 Skill、按白名单注入会话。

mod model;
mod parse;
mod render;
mod scan;
mod session;
#[cfg(test)]
mod tests;

pub use model::{
    CONFIG_FILE, ExtraMcp, MachineScan, MaterializeOutcome, McpInfo, PlatformInfo, PlatformSource,
    ProjectIntegrations, SKILLS_DIR, SharedIntegrations, SharedMcp, SharedSkill, SkillInfo,
};
pub use render::{materialize_skills, render_section, render_section_for};
pub use scan::{
    config_path, detect_machine, detect_machine_in, detect_shared, detect_shared_in,
    load_project_config, shared_from_scan,
};
pub use session::{new_session_with_fallback, session_mcp_servers};
