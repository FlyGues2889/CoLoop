#!/usr/bin/env python3
"""本地 mock ACP Agent：用于 elicitation/create 端到端往返测试。

流程（stdio，换行分隔 JSON-RPC）：
1. initialize：记录客户端声明的 clientCapabilities，回复协议版本与能力；
2. session/new：返回固定 sessionId；
3. session/prompt：依次向客户端发
   - 未知方法 `mock/unknown_method`（期望 -32601）；
   - form 模式 `elicitation/create`（期望 accept + 校验后的 content）；
   - url 模式 `elicitation/create`（期望 accept 且无 content），随后发 `elicitation/complete` 通知；
   最后回复 prompt 结果 `end_turn`。
所有往返记录写入环境变量 MOCK_ACP_TRANSCRIPT 指定的 JSON 文件。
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

TRANSCRIPT = os.environ.get("MOCK_ACP_TRANSCRIPT", "")


def write_transcript(data):
    if not TRANSCRIPT:
        return
    with open(TRANSCRIPT, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)


def send(msg):
    sys.stdout.write(json.dumps(msg, ensure_ascii=False) + "\n")
    sys.stdout.flush()


transcript = {
    "initialized": False,
    "clientCapabilities": None,
    "unknownError": None,
    "formResponse": None,
    "urlResponse": None,
    "completeSent": False,
}
pending = None
prompt_id = None


def send_form_request():
    global pending
    send(
        {
            "jsonrpc": "2.0",
            "id": "mock-el-form",
            "method": "elicitation/create",
            "params": {
                "message": "请确认部署配置",
                "mode": "form",
                "scope": {"sessionId": "mock-session-1", "toolCallId": "call-1"},
                "requestedSchema": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string", "title": "名称"},
                        "count": {"type": "integer", "title": "数量", "minimum": 1, "default": 1},
                        "confirm": {"type": "boolean", "title": "确认"},
                        "env": {
                            "type": "string",
                            "title": "环境",
                            "enum": ["dev", "prod"],
                        },
                    },
                    "required": ["name", "env"],
                },
            },
        }
    )
    pending = "form"


def send_url_request():
    global pending
    send(
        {
            "jsonrpc": "2.0",
            "id": "mock-el-url",
            "method": "elicitation/create",
            "params": {
                "message": "请在浏览器完成授权",
                "mode": "url",
                "elicitationId": "mock-url-1",
                "url": "https://example.com/oauth/authorize?state=mock",
            },
        }
    )
    pending = "url"


def handle_response(msg):
    global pending
    if msg.get("id") == "mock-unknown-1":
        err = msg.get("error") or {}
        transcript["unknownError"] = {
            "code": err.get("code"),
            "message": err.get("message"),
        }
        send_form_request()
        return
    if msg.get("id") == "mock-el-form":
        transcript["formResponse"] = msg.get("result", msg.get("error"))
        send_url_request()
        return
    if msg.get("id") == "mock-el-url":
        transcript["urlResponse"] = msg.get("result", msg.get("error"))
        send(
            {
                "jsonrpc": "2.0",
                "method": "elicitation/complete",
                "params": {"elicitationId": "mock-url-1"},
            }
        )
        transcript["completeSent"] = True
        write_transcript(transcript)
        if prompt_id is not None:
            send(
                {
                    "jsonrpc": "2.0",
                    "id": prompt_id,
                    "result": {"stopReason": "end_turn"},
                }
            )
            pending = None


def handle_request(msg):
    global pending, prompt_id
    method = msg.get("method")
    mid = msg.get("id")
    if method == "initialize":
        transcript["clientCapabilities"] = (msg.get("params") or {}).get("clientCapabilities")
        transcript["initialized"] = True
        send(
            {
                "jsonrpc": "2.0",
                "id": mid,
                "result": {
                    "protocolVersion": 1,
                    "agentCapabilities": {},
                    "authMethods": [],
                },
            }
        )
        return
    if method == "session/new":
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "mock-session-1"}})
        return
    if method == "session/prompt":
        prompt_id = mid
        send(
            {
                "jsonrpc": "2.0",
                "id": "mock-unknown-1",
                "method": "mock/unknown_method",
                "params": {},
            }
        )
        pending = "unknown"
        return
    send(
        {
            "jsonrpc": "2.0",
            "id": mid,
            "error": {"code": -32601, "message": "Method not found: %s" % method},
        }
    )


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