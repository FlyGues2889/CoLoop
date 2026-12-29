//! 会话回复提取：只保留「最新一轮」的助手回答，供回复卡片展示。
//!
//! 一次任务里 Agent 可能输出多段文字，不能简单把所有 `agent_message_chunk` 拼接起来：
//! - 权限审批、工具调用前后的过程说明属于更早的轮次，新回答应替换旧内容；
//! - `session/load` 续聊 / 重连时，Agent 会回放历史会话里的旧消息；
//! - 有的平台（如 WorkBuddy）流式输出结束后，还会把整段消息再完整下发一次。
//!
//! [`ReplyTracker`] 把这些情况统一成「最新一轮」：
//! - 新一轮的第一段文本会替换上一轮，而不是追加；
//! - 同一轮内的流式分片（包括中间夹着思考、用量、工具状态更新）继续拼接；
//! - 出现新的工具调用、新的用户消息，或显式结束当前轮后，下一段文本视为新一轮；
//! - 与当前整轮文本完全相同的分片视为重复下发，直接忽略并结束本轮，避免重复渲染。

/// 跟踪会话里最新一轮助手回答文本。
#[derive(Debug, Clone, Default)]
pub struct ReplyTracker {
    latest: String,
    /// 当前轮是否仍处于「正在接收分片」状态；false 表示下一段文本会开启新一轮并替换旧内容
    open: bool,
}

impl ReplyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 收到一段 `AgentMessageChunk` 文本分片。
    pub fn push(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        if !self.open {
            // 新一轮只由有实际内容的文本开启，忽略纯空白分片
            if chunk.trim().is_empty() {
                return;
            }
            self.latest.clear();
            self.latest.push_str(chunk);
            self.open = true;
            return;
        }
        if self.is_repeat(chunk) {
            // 平台把已流式输出的整段消息又完整下发了一遍：不追加，并结束本轮
            self.open = false;
            return;
        }
        self.latest.push_str(chunk);
    }

    /// 结束当前轮：之后收到的文本视为新一轮，会替换当前内容。
    ///
    /// 若之后没有新文本，[`latest`](Self::latest) 仍保留上一轮内容。
    pub fn finish_round(&mut self) {
        self.open = false;
    }

    /// 清空已收集的内容并结束当前轮（如丢弃历史回放后回到初始状态）。
    pub fn reset(&mut self) {
        self.latest.clear();
        self.open = false;
    }

    /// 当前保留的最新一轮回答文本。
    pub fn latest(&self) -> &str {
        &self.latest
    }

    /// 当前轮是否仍在接收分片。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 判断分片是否是对当前整轮文本的完整重复下发。
    fn is_repeat(&self, chunk: &str) -> bool {
        if chunk == self.latest {
            return true;
        }
        let latest = self.latest.trim();
        let incoming = chunk.trim();
        !latest.is_empty() && latest == incoming
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contiguous_chunks_form_one_round() {
        let mut t = ReplyTracker::new();
        t.push("已");
        t.push("完成");
        t.push("，构建通过。");
        assert_eq!(t.latest(), "已完成，构建通过。");
        assert!(t.is_open());
    }

    #[test]
    fn new_round_after_finish_replaces_instead_of_appending() {
        let mut t = ReplyTracker::new();
        // 第一轮：审批前的说明
        t.push("我先改一下这个文件。");
        // 工具调用 / 新用户消息 / 新的 prompt 都会结束当前轮
        t.finish_round();
        // 第二轮：审批通过后的新回答，替换旧内容而不是追加
        t.push("已完成修改，构建");
        t.push("通过。");
        assert_eq!(t.latest(), "已完成修改，构建通过。");
    }

    #[test]
    fn consecutive_rounds_do_not_grow_accidentally() {
        let mut t = ReplyTracker::new();
        for i in 0..5 {
            t.push(&format!("第 {i} 次权限审批后的说明"));
            t.finish_round();
        }
        t.push("最终回答");
        assert_eq!(t.latest(), "最终回答");
        assert_eq!(t.latest().len(), "最终回答".len());
    }

    #[test]
    fn finish_round_without_new_text_keeps_previous_answer() {
        let mut t = ReplyTracker::new();
        t.push("上一轮的回答");
        t.finish_round();
        assert_eq!(t.latest(), "上一轮的回答");
        // 纯空白分片不会开新一轮覆盖已有回答
        t.push("\n\n");
        assert_eq!(t.latest(), "上一轮的回答");
    }

    #[test]
    fn repeated_full_message_is_not_rendered_twice() {
        // WorkBuddy：流式分片结束后再下发一次完整同文
        let mut t = ReplyTracker::new();
        t.push("已");
        t.push("确认，");
        t.push("无需改动。");
        let full = t.latest().to_string();
        assert_eq!(full, "已确认，无需改动。");
        t.push(&full);
        assert_eq!(t.latest(), "已确认，无需改动。");
        assert!(!t.is_open());

        // 重复下发后，下一轮消息正常替换
        t.push("新的回答");
        assert_eq!(t.latest(), "新的回答");
    }

    #[test]
    fn worked_round_with_mid_stream_thoughts_is_not_split() {
        // 思考、用量、工具状态、权限请求等事件不会调用 finish_round；
        // 只有分片文本进入 tracker，因此句子中途穿插这些事件也不会被截断
        let mut t = ReplyTracker::new();
        t.push("三个评审 agent");
        t.push(" 已并行");
        t.push("启动。我先");
        t.push("更新任务状态。");
        assert_eq!(t.latest(), "三个评审 agent 已并行启动。我先更新任务状态。");
    }

    #[test]
    fn reset_discards_replayed_content() {
        let mut t = ReplyTracker::new();
        t.push("历史会话里回放的旧回答");
        t.reset();
        assert_eq!(t.latest(), "");
        assert!(!t.is_open());
        t.push("本轮的新回答");
        assert_eq!(t.latest(), "本轮的新回答");
    }
}
