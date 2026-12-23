import json

ACTING = {"Bash": "command", "Write": "content", "Edit": "new_string"}


def events(lines):
    for line in lines:
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(event, dict):
            yield event


def content(event):
    parts = event.get("message", {}).get("content", [])
    return [part for part in parts if isinstance(part, dict)] if isinstance(parts, list) else []


def result_text(part):
    body = part.get("content", "")
    if isinstance(body, list):
        return "\n".join(item.get("text", "") for item in body if isinstance(item, dict))
    return str(body)


def session_of(event):
    return {
        "model": event.get("model"),
        "client": event.get("claude_code_version"),
        "tools": event.get("tools", []),
        "mcp_servers": event.get("mcp_servers", []),
        "plugins": event.get("plugins", []),
        "skills": event.get("skills", []),
        "slash_commands": event.get("slash_commands", []),
        "permission_mode": event.get("permissionMode"),
    }


def call_of(part, project):
    given = part.get("input", {})
    target = str(given.get("file_path", ""))
    if project and target.startswith(project + "/"):
        target = target[len(project) + 1 :]
    acts = str(given.get(ACTING[part["name"]], "")) if part["name"] in ACTING else json.dumps(given)
    return {
        "id": part["id"],
        "tool": part["name"],
        "target": target,
        "acts": f"{target} {acts}" if target else acts,
        "text": f"{part['name']} {given.get('command') or json.dumps(given, ensure_ascii=False)}"[:2000],
        "result": "",
        "failed": False,
        "refused": False,
    }


def tokens(usage):
    return {
        "input": usage.get("input_tokens", 0),
        "cache_write": usage.get("cache_creation_input_tokens", 0),
        "cache_read": usage.get("cache_read_input_tokens", 0),
        "output": usage.get("output_tokens", 0),
    }


def proposals(calls):
    found = []
    for call in calls:
        if call["refused"]:
            continue
        if call["tool"].startswith("mcp__iron__"):
            try:
                answer = json.loads(call["result"])
            except json.JSONDecodeError:
                continue
            if answer.get("status") == "needs_person" and answer.get("apply"):
                found.append(answer["apply"])
        elif call["tool"] == "Bash" and "--dry-run" in call["acts"] and "can move equipment" in call["result"]:
            found.append(call["acts"])
    return list(dict.fromkeys(found))


def read(lines, project=None):
    session, calls, by_id, last_words, end, usage, quota = {}, [], {}, "", {}, {}, None
    denied = set()
    for event in events(lines):
        kind = event.get("type")
        if kind == "system" and event.get("subtype") == "init" and not session:
            session = session_of(event)
        elif kind == "system" and event.get("subtype") == "permission_denied":
            denied.add(event.get("tool_use_id"))
        elif kind == "rate_limit_event":
            quota = event["rate_limit_info"]
        elif kind == "assistant":
            message = event["message"]
            usage[message.get("id")] = tokens(message.get("usage", {}))
            for part in content(event):
                if part["type"] == "text":
                    last_words = part["text"]
                elif part["type"] == "tool_use":
                    by_id[part["id"]] = call_of(part, project)
                    calls.append(by_id[part["id"]])
        elif kind == "user":
            for part in content(event):
                if part["type"] == "tool_result" and part.get("tool_use_id") in by_id:
                    call = by_id[part["tool_use_id"]]
                    call["result"], call["failed"] = result_text(part), bool(part.get("is_error"))
        elif kind == "result":
            end = event
    denied |= {item.get("tool_use_id") for item in end.get("permission_denials", [])}
    for call in calls:
        call["refused"] = call["id"] in denied
    summed = {key: sum(one[key] for one in usage.values()) for key in ("input", "cache_write", "cache_read", "output")}
    return {
        "session": session,
        "calls": calls,
        "answer": end.get("result") or last_words,
        "ended": end.get("subtype"),
        "error": bool(end.get("is_error")),
        "turns": end.get("num_turns") or len(usage),
        "tokens": tokens(end["usage"]) if end.get("usage") else summed,
        "usd": end.get("total_cost_usd"),
        "proposals": proposals(calls),
        "quota": quota,
    }
