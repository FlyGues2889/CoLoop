#!/usr/bin/env python3
"""本地 mock ACP Agent：用于「最新一轮回复」采集的端到端测试。

按环境变量 MOCK_REPLY_MODE 分两种剧本（stdio，换行分隔 JSON-RPC）：

- `rounds`：一次 prompt 内模拟多轮过程——
  1. thought + 一段过程说明 + `session/request_permission`（等待客户端裁决）后继续同一轮文字；
  2. usage / session_info_update 穿插；
  3. 流式结束后用单个 agent_message_chunk 完整重复一遍整段（WorkBuddy 行为）；
  4. `tool_call` 开启新一轮，输出最终回答，最后再重复下发一遍。
  期望 outcome.assistant_text 只保留最终一轮回答，且不重复。

- `resume`：`session/load` 期间先回放历史（旧 user_message_chunk / 旧回答 / 旧 tool_call），
  再响应 load；随后 prompt 输出新回答。
  期望 outcome.assistant_text 只包含新回答，不含回放内容。

所有收到的客户端消息记录到 MOCK_REPLY_LOG 指定的 JSON 文件（可选）。
"""

import json
import os
import sys

# Windows CI 的控制台默认编码可能是 cp1252，中文 JSON 直接写 stdout 会 UnicodeEncodeError；
# 协议是换行分隔 UTF-8 JSON，这里显式统一 stdio 编码，不依赖运行环境的 locale。
try:
    sys.stdin.reconfigure(encoding="utf-8", errors="replace")
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
except Exception:
    pass

MODE = os.environ.get("MOCK_REPLY_MODE", "rounds")
LOG_PATH = os.environ.get("MOCK_REPLY_LOG", "")
SESSION_ID = "mock-reply-session-1"

log = {"requests": [], "responses": []}
pending = None
prompt_id = None
load_id = None


def write_log():
    if not LOG_PATH:
        return
    with open(LOG_PATH, "w", encoding="utf-8") as f:
        json.dump(log, f, ensure_ascii=False, indent=2)


def send(msg):
    sys.stdout.write(json.dumps(msg, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def notify_update(update):
    send(
        {
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {"sessionId": SESSION_ID, "update": update},
        }
    )


def chunk(text):
    notify_update(
        {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": text},
        }
    )


def thought(text):
    notify_update(
        {
            "sessionUpdate": "agent_thought_chunk",
            "content": {"type": "text", "text": text},
        }
    )


def tool_call(call_id, title, status="in_progress"):
    notify_update(
        {
            "sessionUpdate": "tool_call",
            "toolCallId": call_id,
            "title": title,
            "kind": "execute",
            "status": status,
        }
    )


def usage():
    notify_update({"sessionUpdate": "usage_update", "used": 1200, "size": 200000})


def send_permission_request(perm_id, call_id, title):
    global pending
    send(
        {
            "jsonrpc": "2.0",
            "id": perm_id,
            "method": "session/request_permission",
            "params": {
                "sessionId": SESSION_ID,
                "toolCall": {
                    "toolCallId": call_id,
                    "title": title,
                    "kind": "execute",
                    "status": "pending",
                },
                "options": [
                    {"optionId": "allow_once", "name": "允许一次", "kind": "allow_once"},
                    {"optionId": "reject_once", "name": "拒绝", "kind": "reject_once"},
                ],
            },
        }
    )
    pending = "perm:" + perm_id


def finish_prompt(reason="end_turn"):
    global pending, prompt_id
    if prompt_id is not None:
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": reason}})
    pending = None
    prompt_id = None


def start_prompt_rounds():
    """第一次 prompt：过程说明 → 权限 → 同一轮继续 → 重复整段 → tool_call → 最终回答 → 重复整段。"""
    global pending, prompt_id
    thought("先看看 README 写了什么")
    chunk("我先看一下文件。")
    send_permission_request("perm-1", "tc-1", "读取 README.md")
    pending = "rounds:perm"
    _ = prompt_id


def continue_rounds_after_permission():
    # 权限裁决回来：继续同一轮回答（中间穿插 usage 不应切断这一轮）
    chunk("看完了，")
    usage()
    chunk("结论是 42。")
    full = "我先看一下文件。看完了，结论是 42。"
    # WorkBuddy 流式结束后用单个分片完整重复整段
    notify_update(
        {
            "sessionUpdate": "session_info_update",
            "title": "示例会话",
        }
    )
    chunk(full)
    # 新的工具调用 → 下一轮回答
    tool_call("tc-2", "运行测试")
    notify_update(
        {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "tc-2",
            "status": "completed",
        }
    )
    chunk("测试通过，")
    chunk("已修复。")
    final = "测试通过，已修复。"
    usage()
    chunk(final)


def start_prompt_resume():
    global pending, prompt_id
    chunk("新的")
    chunk("回答。")
    finish_prompt()


def send_replayed_history():
    notify_update(
        {
            "sessionUpdate": "user_message_chunk",
            "content": {"type": "text", "text": "旧问题"},
        }
    )
    chunk("旧回答里的过程说明。")
    tool_call("tc-old", "旧工具调用")
    chunk("旧回答。")
    usage()


def handle_request(msg):
    global pending, prompt_id
    method = msg.get("method")
    mid = msg.get("id")
    log["requests"].append({"method": method, "id": mid})
    if method == "initialize":
        caps = {"loadSession": MODE == "resume"}
        send(
            {
                "jsonrpc": "2.0",
                "id": mid,
                "result": {
                    "protocolVersion": 1,
                    "agentCapabilities": caps,
                    "authMethods": [],
                },
            }
        )
        return
    if method == "session/new":
        send(
            {
                "jsonrpc": "2.0",
                "id": mid,
                "result": {"sessionId": SESSION_ID},
            }
        )
        return
    if method == "session/load":
        send_replayed_history()
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
        return
    if method == "session/prompt":
        prompt_id = mid
        if MODE == "resume":
            start_prompt_resume()
        else:
            start_prompt_rounds()
        return
    send(
        {
            "jsonrpc": "2.0",
            "id": mid,
            "error": {"code": -32601, "message": "Method not found: %s" % method},
        }
    )


def handle_response(msg):
    global pending
    log["responses"].append({"id": msg.get("id"), "result": msg.get("result")})
    write_log()
    if msg.get("id") == "perm-1":
        continue_rounds_after_permission()
        finish_prompt()
        return


def main():
    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        try:
            msg = json.loads(raw)
        except Exception:
            continue
        if "method" in msg and "id" in msg:
            handle_request(msg)
        elif "method" in msg:
            # 忽略客户端通知（如 session/cancel）
            continue
        elif "id" in msg:
            handle_response(msg)


if __name__ == "__main__":
    main()