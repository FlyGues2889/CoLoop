use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

use super::scan::RawMcp;

pub(crate) fn parse_opencode(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let Some(servers) = root
        .get("mcp")
        .and_then(|m| m.get("servers"))
        .and_then(|s| s.as_object())
    else {
        return Err("缺少 mcp.servers 对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, true));
    }
    Ok(out)
}

pub(crate) fn parse_workbuddy(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let Some(servers) = root.get("mcpServers").and_then(|s| s.as_object()) else {
        return Err("缺少 mcpServers 对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, false));
    }
    Ok(out)
}

fn raw_from_json(val: &Value, opencode: bool) -> RawMcp {
    let mut raw = RawMcp::default();
    if let Some(ty) = val
        .get("type")
        .or_else(|| val.get("transport"))
        .and_then(|v| v.as_str())
    {
        raw.transport = ty.to_string();
    }
    if let Some(cmd) = val.get("command") {
        if let Some(s) = cmd.as_str() {
            raw.command = Some(s.to_string());
        } else if let Some(arr) = cmd.as_array() {
            let mut items = arr.iter().filter_map(|v| v.as_str().map(str::to_string));
            raw.command = items.next();
            raw.args.extend(items);
        }
    }
    if let Some(args) = val.get("args").and_then(|v| v.as_array()) {
        raw.args
            .extend(args.iter().filter_map(|v| v.as_str().map(str::to_string)));
    }
    if let Some(url) = val
        .get("url")
        .or_else(|| val.get("httpUrl"))
        .or_else(|| val.get("serverUrl"))
        .and_then(|v| v.as_str())
    {
        raw.url = Some(url.to_string());
    }
    let env_key = if opencode { "environment" } else { "env" };
    if let Some(obj) = val
        .get(env_key)
        .or_else(|| val.get("env"))
        .and_then(|v| v.as_object())
    {
        for (k, v) in obj {
            if let Some(s) = json_scalar(v) {
                raw.env.push((k.clone(), s));
            }
        }
    }
    if let Some(obj) = val.get("headers").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(s) = json_scalar(v) {
                raw.headers.push((k.clone(), s));
            }
        }
    }
    raw
}

fn json_scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

// ---------------- Claude / Codex / Antigravity 配置解析 ----------------

pub(crate) fn parse_claude(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let Some(servers) = root.get("mcpServers") else {
        return Ok(BTreeMap::new());
    };
    let Some(servers) = servers.as_object() else {
        return Err("mcpServers 不是对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, false));
    }
    Ok(out)
}

pub(crate) fn parse_antigravity(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let servers = root
        .get("mcpServers")
        .or_else(|| root.get("mcp").and_then(|m| m.get("servers")));
    let Some(servers) = servers else {
        return Ok(BTreeMap::new());
    };
    let Some(servers) = servers.as_object() else {
        return Err("mcpServers 不是对象".to_string());
    };
    let mut out = BTreeMap::new();
    for (name, val) in servers {
        out.insert(name.clone(), raw_from_json(val, false));
    }
    Ok(out)
}

fn unquote_toml_key(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        return s[1..s.len() - 1].to_string();
    }
    s.to_string()
}

fn split_toml_key_path(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in s.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                } else if c == '.' {
                    parts.push(cur.trim().to_string());
                    cur.clear();
                } else {
                    cur.push(c);
                }
            }
        }
    }
    parts.push(cur.trim().to_string());
    parts
        .into_iter()
        .map(|p| unquote_toml_key(&p))
        .filter(|p| !p.is_empty())
        .collect()
}

fn toml_string(val: &str) -> Option<String> {
    let s = val.trim();
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return Some(s[1..s.len() - 1].to_string());
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        }
        return Some(out);
    }
    None
}

fn toml_string_array(val: &str) -> Result<Vec<String>, String> {
    let s = val.trim().trim_end_matches(',').trim();
    let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) else {
        return Err(format!("数组格式无效：{s}"));
    };
    let mut out = Vec::new();
    for part in split_flow(inner, ',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        match toml_string(p) {
            Some(v) => out.push(v),
            None => return Err(format!("数组项不是字符串：{p}")),
        }
    }
    Ok(out)
}

pub(crate) fn parse_codex(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let raw_lines: Vec<&str> = text.lines().collect();
    let mut out: BTreeMap<String, RawMcp> = BTreeMap::new();
    let mut current: Option<String> = None;
    let mut env_section: Option<String> = None;
    let mut i = 0;
    while i < raw_lines.len() {
        let line = strip_yaml_comment(raw_lines[i]).trim().to_string();
        let line_no = i + 1;
        i += 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line.starts_with("[[") {
                current = None;
                env_section = None;
                continue;
            }
            let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
                return Err(format!("TOML 解析失败：第 {line_no} 行节头未闭合"));
            };
            let parts = split_toml_key_path(inner);
            if parts.first().map(|s| s.as_str()) == Some("mcp_servers") && parts.len() >= 2 {
                let name = parts[1].clone();
                if parts.len() == 2 {
                    out.entry(name.clone()).or_default();
                    current = Some(name);
                    env_section = None;
                } else if parts.get(2).map(|s| s.as_str()) == Some("env") {
                    out.entry(name.clone()).or_default();
                    env_section = Some(name);
                    current = None;
                } else {
                    current = None;
                    env_section = None;
                }
            } else {
                current = None;
                env_section = None;
            }
            continue;
        }
        let Some(eq) = line.find('=') else {
            continue;
        };
        let key = unquote_toml_key(line[..eq].trim());
        let mut val = line[eq + 1..].trim().to_string();
        if val.starts_with('[') && !val.ends_with(']') {
            while i < raw_lines.len() {
                let next = strip_yaml_comment(raw_lines[i]).trim().to_string();
                i += 1;
                val.push(' ');
                val.push_str(&next);
                if next.trim_end_matches(',').ends_with(']') {
                    break;
                }
            }
        }
        if let Some(name) = &env_section {
            if let Some(s) = toml_string(&val) {
                out.entry(name.clone()).or_default().env.push((key, s));
            }
        } else if let Some(name) = &current {
            let raw = out.entry(name.clone()).or_default();
            match key.as_str() {
                "command" => {
                    if let Some(s) = toml_string(&val) {
                        raw.command = Some(s);
                    }
                }
                "args" => raw.args = toml_string_array(&val)?,
                "url" => {
                    if let Some(s) = toml_string(&val) {
                        raw.url = Some(s);
                    }
                }
                "transport" | "type" => {
                    if let Some(s) = toml_string(&val) {
                        raw.transport = s;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

// ---------------- DSH YAML patch 解析 ----------------

#[derive(Debug, Clone, PartialEq)]
enum Yaml {
    Null,
    Scalar(String),
    Seq(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
}

impl Yaml {
    fn get(&self, key: &str) -> Option<&Yaml> {
        let Yaml::Map(entries) = self else {
            return None;
        };
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Yaml::Scalar(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_seq(&self) -> Option<&[Yaml]> {
        match self {
            Yaml::Seq(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    fn as_map(&self) -> Option<&[(String, Yaml)]> {
        match self {
            Yaml::Map(v) => Some(v.as_slice()),
            _ => None,
        }
    }
}

struct YamlLine {
    indent: usize,
    text: String,
}

fn strip_yaml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if q == '\'' && c == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        i += 2;
                        continue;
                    }
                    quote = None;
                } else if q == '"' && c == '"' {
                    if i > 0 && chars[i - 1] == '\\' {
                        // 转义引号，继续
                    } else {
                        quote = None;
                    }
                }
            }
            None => {
                if c == '\'' || c == '"' {
                    quote = Some(c);
                } else if c == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
                    let byte_idx = line
                        .char_indices()
                        .nth(i)
                        .map(|(b, _)| b)
                        .unwrap_or(line.len());
                    return &line[..byte_idx];
                }
            }
        }
        i += 1;
    }
    line
}

fn parse_yaml(text: &str) -> Result<Yaml, String> {
    let mut lines: Vec<YamlLine> = Vec::new();
    for raw in text.lines() {
        let no_comment = strip_yaml_comment(raw).trim_end();
        if no_comment.trim().is_empty() {
            continue;
        }
        let indent = no_comment.len() - no_comment.trim_start_matches(' ').len();
        let t = no_comment.trim().to_string();
        if t == "---" || t == "..." {
            continue;
        }
        lines.push(YamlLine { indent, text: t });
    }
    if lines.is_empty() {
        return Ok(Yaml::Null);
    }
    let indent = lines[0].indent;
    let (val, _) = parse_yaml_block(&lines, 0, indent)?;
    Ok(val)
}

fn parse_yaml_block(lines: &[YamlLine], i: usize, indent: usize) -> Result<(Yaml, usize), String> {
    if i >= lines.len() {
        return Ok((Yaml::Null, i));
    }
    let t = &lines[i].text;
    if t == "-" || t.starts_with("- ") {
        parse_yaml_seq(lines, i, indent)
    } else {
        parse_yaml_map(lines, i, indent)
    }
}

fn split_yaml_key(s: &str) -> Option<(String, String)> {
    let chars: Vec<char> = s.chars().collect();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if q == '\'' && c == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        i += 2;
                        continue;
                    }
                    quote = None;
                } else if q == '"' && c == '"' && (i == 0 || chars[i - 1] != '\\') {
                    quote = None;
                }
            }
            None => {
                if c == '\'' || c == '"' {
                    quote = Some(c);
                } else if c == ':' && (i + 1 >= chars.len() || chars[i + 1].is_whitespace()) {
                    let key: String = chars[..i].iter().collect();
                    let val: String = chars[i + 1..].iter().collect();
                    let key = unquote_yaml_scalar(key.trim());
                    if key.is_empty() {
                        return None;
                    }
                    return Some((key, val.trim().to_string()));
                }
            }
        }
        i += 1;
    }
    None
}

fn parse_yaml_map(
    lines: &[YamlLine],
    mut i: usize,
    indent: usize,
) -> Result<(Yaml, usize), String> {
    let mut map = Vec::new();
    while i < lines.len() && lines[i].indent == indent {
        let text = &lines[i].text;
        if text == "-" || text.starts_with("- ") {
            break;
        }
        let Some((key, rest)) = split_yaml_key(text) else {
            return Err(format!("无法解析第 {} 行：{text}", i + 1));
        };
        i += 1;
        let val = if rest.is_empty() {
            if i < lines.len() && lines[i].indent > indent {
                let child_indent = lines[i].indent;
                let (v, ni) = parse_yaml_block(lines, i, child_indent)?;
                i = ni;
                v
            } else {
                Yaml::Null
            }
        } else {
            parse_yaml_scalar(&rest)?
        };
        map.push((key, val));
    }
    Ok((Yaml::Map(map), i))
}

fn parse_yaml_seq(
    lines: &[YamlLine],
    mut i: usize,
    indent: usize,
) -> Result<(Yaml, usize), String> {
    let mut seq = Vec::new();
    while i < lines.len()
        && lines[i].indent == indent
        && (lines[i].text == "-" || lines[i].text.starts_with("- "))
    {
        let text = &lines[i].text;
        let rest = text[1..].trim_start();
        if rest.is_empty() {
            i += 1;
            if i < lines.len() && lines[i].indent > indent {
                let child_indent = lines[i].indent;
                let (v, ni) = parse_yaml_block(lines, i, child_indent)?;
                i = ni;
                seq.push(v);
            } else {
                seq.push(Yaml::Null);
            }
            continue;
        }
        if let Some((key, rest_val)) = split_yaml_key(rest) {
            let key_offset = text.len() - text[1..].trim_start().len();
            let key_indent = indent + key_offset;
            let mut map = Vec::new();
            i += 1;
            let val = if rest_val.is_empty() {
                if i < lines.len() && lines[i].indent > indent {
                    let child_indent = lines[i].indent;
                    let (v, ni) = parse_yaml_block(lines, i, child_indent)?;
                    i = ni;
                    v
                } else {
                    Yaml::Null
                }
            } else {
                parse_yaml_scalar(&rest_val)?
            };
            map.push((key, val));
            if i < lines.len() && lines[i].indent == key_indent {
                let (more, ni) = parse_yaml_map(lines, i, key_indent)?;
                i = ni;
                if let Yaml::Map(entries) = more {
                    map.extend(entries);
                }
            }
            seq.push(Yaml::Map(map));
        } else {
            seq.push(parse_yaml_scalar(rest)?);
            i += 1;
        }
    }
    Ok((Yaml::Seq(seq), i))
}

fn parse_yaml_scalar(s: &str) -> Result<Yaml, String> {
    let s = s.trim();
    if s.starts_with('[') {
        let inner = s
            .strip_prefix('[')
            .and_then(|x| x.strip_suffix(']'))
            .ok_or_else(|| format!("流程列表未闭合：{s}"))?;
        let mut items = Vec::new();
        for part in split_flow(inner, ',') {
            let part = part.trim();
            if !part.is_empty() {
                items.push(parse_yaml_scalar(part)?);
            }
        }
        return Ok(Yaml::Seq(items));
    }
    if s.starts_with('{') {
        let inner = s
            .strip_prefix('{')
            .and_then(|x| x.strip_suffix('}'))
            .ok_or_else(|| format!("流程映射未闭合：{s}"))?;
        let mut map = Vec::new();
        for part in split_flow(inner, ',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((k, v)) = split_yaml_key(part) else {
                return Err(format!("无法解析流程映射项：{part}"));
            };
            map.push((k, parse_yaml_scalar(&v)?));
        }
        return Ok(Yaml::Map(map));
    }
    Ok(Yaml::Scalar(unquote_yaml_scalar(s)))
}

fn split_flow(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                cur.push(c);
                if q == '\'' && c == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        cur.push('\'');
                        i += 2;
                        continue;
                    }
                    quote = None;
                } else if q == '"' && c == '"' && (i == 0 || chars[i - 1] != '\\') {
                    quote = None;
                }
            }
            None => {
                if c == '\'' || c == '"' {
                    quote = Some(c);
                    cur.push(c);
                } else if c == '[' || c == '{' {
                    depth += 1;
                    cur.push(c);
                } else if c == ']' || c == '}' {
                    depth = depth.saturating_sub(1);
                    cur.push(c);
                } else if c == sep && depth == 0 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.push(c);
                }
            }
        }
        i += 1;
    }
    out.push(cur);
    out
}

fn unquote_yaml_scalar(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return s[1..s.len() - 1].replace("''", "'");
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        }
        return out;
    }
    s.to_string()
}

fn collect_dsh_mcp_nodes<'a>(node: &'a Yaml, out: &mut Vec<&'a Yaml>) {
    match node {
        Yaml::Seq(items) => {
            for it in items {
                collect_dsh_mcp_nodes(it, out);
            }
        }
        Yaml::Map(entries) => {
            let is_mcp = entries
                .iter()
                .any(|(k, v)| k == "name" && v.as_str() == Some("@deepseek-ai/dsh-mcp-client"));
            if is_mcp {
                out.push(node);
                return;
            }
            for (_, v) in entries {
                collect_dsh_mcp_nodes(v, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn parse_dsh(path: &Path) -> Result<BTreeMap<String, RawMcp>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取失败：{e}"))?;
    let root = parse_yaml(&text).map_err(|e| format!("YAML 解析失败：{e}"))?;
    let mut nodes = Vec::new();
    collect_dsh_mcp_nodes(&root, &mut nodes);
    let mut out = BTreeMap::new();
    for node in nodes {
        let Some(config) = node.get("config") else {
            continue;
        };
        let id = node.get("id").and_then(|v| v.as_str());
        let Some(name) = config
            .get("serverName")
            .and_then(|v| v.as_str())
            .or(id)
            .filter(|s| !s.trim().is_empty())
        else {
            continue;
        };
        let mut raw = RawMcp::default();
        if let Some(t) = config
            .get("transport")
            .or_else(|| config.get("type"))
            .and_then(|v| v.as_str())
        {
            raw.transport = t.to_string();
        }
        if let Some(c) = config.get("command").and_then(|v| v.as_str()) {
            raw.command = Some(c.to_string());
        }
        if let Some(seq) = config.get("args").and_then(|v| v.as_seq()) {
            raw.args
                .extend(seq.iter().filter_map(|v| v.as_str().map(str::to_string)));
        }
        if let Some(url) = config.get("url").and_then(|v| v.as_str()) {
            raw.url = Some(url.to_string());
        }
        if let Some(entries) = config.get("env").and_then(|v| v.as_map()) {
            for (k, v) in entries {
                if let Some(s) = v.as_str() {
                    raw.env.push((k.clone(), s.to_string()));
                }
            }
        }
        if let Some(entries) = config.get("headers").and_then(|v| v.as_map()) {
            for (k, v) in entries {
                if let Some(s) = v.as_str() {
                    raw.headers.push((k.clone(), s.to_string()));
                }
            }
        }
        out.insert(name.to_string(), raw);
    }
    Ok(out)
}

// ---------------- 知识库段落 ----------------
