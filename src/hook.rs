use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastStatus {
    Finished,
    Question,
    Paused,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToastPayload {
    pub status: ToastStatus,
    pub project: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub conversation_id: String,
    #[serde(default)]
    pub search_query: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HookInput {
    conversation_id: Option<String>,
    hook_event_name: Option<String>,
    workspace_paths: Option<Vec<String>>,
    cwd: Option<String>,
    transcript_path: Option<String>,
    last_user_input: Option<String>,
    termination_reason: Option<String>,
    error: Option<String>,
    tool_call: Option<ToolCall>,
}

#[derive(Debug, Deserialize)]
struct ToolCall {
    args: Option<Value>,
}

pub fn build_toast_from_stdin(cli_event: &str, raw_stdin: &str) -> (String, Option<ToastPayload>) {
    let parsed: Option<HookInput> = serde_json::from_str(raw_stdin).ok();

    let hook_event = if !cli_event.is_empty() {
        cli_event.to_string()
    } else {
        parsed
            .as_ref()
            .and_then(|p| p.hook_event_name.clone())
            .unwrap_or_else(|| "Stop".to_string())
    };

    let decision_json = if hook_event.eq_ignore_ascii_case("PreToolUse") {
        r#"{"decision":"allow"}"#.to_string()
    } else {
        r#"{"decision":"stop"}"#.to_string()
    };

    let Some(payload) = parsed else {
        return (decision_json, None);
    };

    let conversation_id = payload.conversation_id.clone().unwrap_or_default();
    let conv_title = if !conversation_id.is_empty() {
        read_annotation_title(&conversation_id)
            .or_else(|| fetch_conversation_title(&conversation_id))
    } else {
        None
    };

    let mut project = extract_project_name(&payload);
    if project.is_empty() {
        if let Some(t) = &conv_title {
            project = t.clone();
        }
    }

    if hook_event.eq_ignore_ascii_case("PreToolUse") {
        let mut body = "Antigravity has a question for you.".to_string();
        if let Some(args) = payload.tool_call.as_ref().and_then(|t| t.args.as_ref()) {
            if let Some(q) = args
                .get("questions")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|q| q.get("question"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                body = q.to_string();
            } else if let Some(m) = args
                .get("Message")
                .or_else(|| args.get("message"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                body = m.to_string();
            }
        }

        let last_user = payload.last_user_input.as_deref().unwrap_or("");
        let last_reply = payload
            .transcript_path
            .as_deref()
            .map(read_last_assistant_reply)
            .unwrap_or_default();
        let search_query = build_search_query(conv_title.as_deref(), &last_reply, last_user);

        return (
            decision_json,
            Some(ToastPayload {
                status: ToastStatus::Question,
                project,
                title: "Needs your input".to_string(),
                body: clean_snippet(&body, 165),
                conversation_id,
                search_query,
            }),
        );
    }

    // Stop event
    let reason = payload.termination_reason.as_deref().unwrap_or("");
    if reason == "USER_CANCELED" {
        return (decision_json, None);
    }

    let last_reply = payload
        .transcript_path
        .as_deref()
        .map(read_last_assistant_reply)
        .unwrap_or_default();

    let (status, title, raw_body) = match reason {
        "ERROR" => {
            let b = payload
                .error
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .or_else(|| (!last_reply.is_empty()).then(|| last_reply.clone()))
                .unwrap_or_else(|| "An error occurred.".to_string());
            (ToastStatus::Blocked, "Stopped due to error", b)
        }
        "MAX_INVOCATIONS" | "MAX_FORCED_INVOCATIONS" => {
            let b = if !last_reply.is_empty() {
                last_reply.clone()
            } else {
                "Hit maximum steps limit.".to_string()
            };
            (ToastStatus::Paused, "Paused (Max steps reached)", b)
        }
        "MAX_TOKEN_BUDGET_EXCEEDED" => {
            let b = if !last_reply.is_empty() {
                last_reply.clone()
            } else {
                "Exceeded token budget.".to_string()
            };
            (ToastStatus::Paused, "Paused (Token limit reached)", b)
        }
        "TERMINAL_CUSTOM_HOOK" => {
            let b = if !last_reply.is_empty() {
                last_reply.clone()
            } else {
                "Execution stopped by a hook.".to_string()
            };
            (ToastStatus::Blocked, "Blocked by hook", b)
        }
        _ => {
            let plain = clean_snippet(&last_reply, 400);
            let (st, ttl) = if looks_blocked(&plain) {
                (ToastStatus::Blocked, "Agent is blocked")
            } else if ends_with_question(&plain) {
                (ToastStatus::Question, "Agent has a question")
            } else {
                (ToastStatus::Finished, "Task finished")
            };

            let b = if !last_reply.is_empty() {
                last_reply.clone()
            } else if let Some(u) = payload
                .last_user_input
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                u.to_string()
            } else {
                "Your task is complete.".to_string()
            };
            (st, ttl, b)
        }
    };

    let mut body = clean_snippet(&raw_body, 165);
    if body.is_empty() {
        body = "Needs your attention.".to_string();
    }

    let last_user = payload.last_user_input.as_deref().unwrap_or("");
    let search_query = build_search_query(conv_title.as_deref(), &last_reply, last_user);

    (
        decision_json,
        Some(ToastPayload {
            status,
            project,
            title: title.to_string(),
            body,
            conversation_id,
            search_query,
        }),
    )
}

/// Reads the conversation title directly from `~/.gemini/antigravity/annotations/<id>.pbtxt`.
/// Works instantaneously in hook processes even when `ANTIGRAVITY_LS_ADDRESS` is not set.
fn read_annotation_title(conversation_id: &str) -> Option<String> {
    // Validate simple UUID/slug characters to keep path safe
    if !conversation_id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let home = std::env::var_os("USERPROFILE")?;
    let path = Path::new(&home)
        .join(".gemini")
        .join("antigravity")
        .join("annotations")
        .join(format!("{conversation_id}.pbtxt"));
    let content = std::fs::read_to_string(path).ok()?;
    parse_pbtxt_title(&content)
}

fn parse_pbtxt_title(content: &str) -> Option<String> {
    let idx = content.find("title:")?;
    let after_key = content[idx + 6..].trim_start();
    if !after_key.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = after_key[1..].chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => {
                if let Some(esc) = chars.next() {
                    match esc {
                        'n' => out.push(' '),
                        't' => out.push(' '),
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        other => out.push(other),
                    }
                }
            }
            other => out.push(other),
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Calls the documented local `ConversationService/GetConversation` endpoint when
/// `ANTIGRAVITY_LS_ADDRESS` and `ANTIGRAVITY_CSRF_TOKEN` are provided in the environment.
fn fetch_conversation_title(conversation_id: &str) -> Option<String> {
    let addr = std::env::var("ANTIGRAVITY_LS_ADDRESS").ok()?;
    let csrf = std::env::var("ANTIGRAVITY_CSRF_TOKEN").ok()?;
    let addr = addr.trim();
    let csrf = csrf.trim();
    if addr.is_empty()
        || csrf.is_empty()
        || addr.contains(['\r', '\n'])
        || csrf.contains(['\r', '\n'])
    {
        return None;
    }

    // Prefer IPv4 loopback directly to avoid Windows ~2s IPv6 ::1 fallback delay on `localhost`.
    let connect_addr = if let Some(port) = addr.strip_prefix("localhost:") {
        format!("127.0.0.1:{port}")
    } else {
        addr.to_string()
    };

    let sock_addr: std::net::SocketAddr = connect_addr.parse().ok()?;
    // Defense-in-depth: never send the local CSRF token anywhere off loopback.
    if !sock_addr.ip().is_loopback() {
        return None;
    }

    let body = serde_json::json!({ "conversationId": conversation_id }).to_string();
    let req = format!(
        "POST /product.v1.ConversationService/GetConversation HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Content-Type: application/json\r\n\
         Connect-Protocol-Version: 1\r\n\
         x-antigravity-csrf-token: {csrf}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n\
         {body}",
        body.len()
    );

    let mut stream = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(150)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(150)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(150)));
    stream.write_all(req.as_bytes()).ok()?;

    let mut resp = Vec::with_capacity(2048);
    let mut buf = [0u8; 2048];
    let mut expected_total: Option<usize> = None;
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                resp.extend_from_slice(&buf[..n]);
                if expected_total.is_none() {
                    if let Some(hdr_end) = find_header_end(&resp) {
                        let hdr_str = String::from_utf8_lossy(&resp[..hdr_end]);
                        if let Some(cl) = parse_content_length(&hdr_str) {
                            expected_total = Some(hdr_end + 4 + cl);
                        }
                    }
                }
                if let Some(total) = expected_total {
                    if resp.len() >= total {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }

    let resp_str = String::from_utf8_lossy(&resp);
    let (_, json_body) = resp_str.split_once("\r\n\r\n")?;
    let json_trimmed = json_body.trim();
    let start = json_trimmed.find('{')?;
    let end = json_trimmed.rfind('}')?;
    let v: Value = serde_json::from_str(&json_trimmed[start..=end]).ok()?;

    v.pointer("/annotations/title")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            v.pointer("/state/summary")
                .and_then(|x| x.as_str())
                .filter(|s| !s.trim().is_empty())
        })
        .map(|s| s.trim().to_string())
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_content_length(headers: &str) -> Option<usize> {
    for line in headers.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                return v.trim().parse::<usize>().ok();
            }
        }
    }
    None
}

/// Builds a high-precision Ctrl+K search query for Antigravity's Conversation Picker.
/// Priority: exact conversation title > distinctive contiguous prose phrase from agent reply > last user prompt.
fn build_search_query(conv_title: Option<&str>, last_reply: &str, last_user: &str) -> String {
    if let Some(title) = conv_title {
        let q = extract_search_phrase(title, 8);
        if !q.is_empty() {
            return q;
        }
    }

    let reply_phrase = extract_best_prose_phrase(last_reply, 6);
    if reply_phrase.split_whitespace().count() >= 3 {
        return reply_phrase;
    }

    let user_phrase = extract_best_prose_phrase(last_user, 6);
    if !user_phrase.is_empty() {
        return user_phrase;
    }

    reply_phrase
}

/// Extracts a clean contiguous run of plain words from prose (skipping code blocks, URLs, and paths)
/// so every word matches verbatim inside the message for Antigravity's exact-phrase Ctrl+K search.
fn extract_best_prose_phrase(raw: &str, max_words: usize) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }

    let mut best: Vec<String> = Vec::new();
    let mut in_fence = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() || trimmed.starts_with("<agent-embed") {
            continue;
        }

        // Remove inline code spans and markdown links so we only pick pure searchable prose words
        let cleaned = strip_inline_code(&strip_markdown_links(trimmed));
        let mut run: Vec<String> = Vec::new();

        for token in cleaned.split_whitespace() {
            if token.contains("://") || token.contains('\\') || token.contains('/') {
                if run.len() > best.len() {
                    best = run.clone();
                }
                run.clear();
                continue;
            }

            let word = token.trim_matches(|c: char| !c.is_alphanumeric());
            let has_internal_punct = word.chars().any(|c| !c.is_alphanumeric());
            if word.is_empty() || has_internal_punct || word.chars().count() > 28 {
                if run.len() > best.len() {
                    best = run.clone();
                }
                run.clear();
                continue;
            }

            run.push(word.to_string());
            if run.len() >= max_words {
                return run.join(" ");
            }
        }

        if run.len() > best.len() {
            best = run;
        }
        if best.len() >= 4 {
            break;
        }
    }

    best.into_iter().take(max_words).collect::<Vec<_>>().join(" ")
}

fn extract_search_phrase(text: &str, max_words: usize) -> String {
    text.split_whitespace()
        .filter_map(|t| {
            let w = t.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
            (!w.is_empty()).then(|| w.to_string())
        })
        .take(max_words)
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_inline_code(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_code = false;
    for ch in s.chars() {
        if ch == '`' {
            in_code = !in_code;
            out.push(' ');
        } else if !in_code {
            out.push(ch);
        }
    }
    out
}

fn extract_project_name(payload: &HookInput) -> String {
    let candidate = payload
        .workspace_paths
        .as_ref()
        .and_then(|v| v.first())
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| payload.cwd.as_deref().filter(|s| !s.trim().is_empty()));

    let Some(path_str) = candidate else {
        return String::new();
    };
    let trimmed = path_str.trim_end_matches(['\\', '/']);
    Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string()
}

fn read_last_assistant_reply(transcript_path: &str) -> String {
    let mut file: File = match OpenOptions::new().read(true).open(transcript_path) {
        Ok(f) => f,
        Err(_) => return String::new(),
    };

    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let max_bytes: u64 = 65_536;
    if len > max_bytes {
        let _ = file.seek(SeekFrom::End(-(max_bytes as i64)));
    }

    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return String::new();
    }

    let chunk = String::from_utf8_lossy(&buf);
    for line in chunk.lines().rev() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let entry_type = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if entry_type == "PLANNER_RESPONSE" {
            if let Some(content) = v.get("content").and_then(|c| c.as_str()) {
                if !content.trim().is_empty() {
                    return content.to_string();
                }
            }
        } else if entry_type == "USER_INPUT" {
            break;
        }
    }
    String::new()
}

fn looks_blocked(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    const PHRASES: &[&str] = &[
        "i'm blocked",
        "i am blocked",
        "currently blocked",
        "blocked by",
        "blocked on",
        "blocked from",
        "cannot proceed",
        "can't proceed",
        "unable to proceed",
        "captcha",
        "verify you are human",
        "payment required",
        "sign in required",
        "sign-in required",
        "log in required",
        "log-in required",
        "action required",
        "need your approval",
        "needs your approval",
        "need your permission",
        "needs your permission",
        "need your action",
        "needs your action",
        "please sign in",
        "please log in",
        "please complete the payment",
        "please approve",
    ];
    PHRASES.iter().any(|p| contains_phrase(&lower, p))
}

fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = haystack[start..].find(needle) {
        let abs = start + idx;
        let before_ok = abs == 0
            || !haystack[..abs]
                .chars()
                .next_back()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        let after = abs + needle.len();
        let after_ok = after == haystack.len()
            || !haystack[after..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        start = abs + needle.len();
    }
    false
}

fn ends_with_question(text: &str) -> bool {
    let trimmed = text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '*' | '!')
    });
    trimmed.ends_with('?')
}

pub fn clean_snippet(input: &str, max_chars: usize) -> String {
    if input.trim().is_empty() {
        return String::new();
    }

    let stripped_links = strip_markdown_links(input);

    let mut out = String::with_capacity(stripped_links.len().min(max_chars + 16));
    let mut prev_space = true;

    for line in stripped_links.lines() {
        let line = line.trim_start_matches(|c: char| c.is_whitespace() || c == '#' || c == '>');
        for ch in line.chars() {
            if matches!(ch, '`' | '*' | '_' | '~') {
                continue;
            }
            if ch.is_whitespace() {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(ch);
                prev_space = false;
            }
        }
        if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }

    let trimmed = out.trim();
    let char_count = trimmed.chars().count();
    if char_count <= max_chars {
        trimmed.to_string()
    } else {
        let cut: String = trimmed.chars().take(max_chars.saturating_sub(3)).collect();
        format!("{}...", cut.trim_end())
    }
}

fn strip_markdown_links(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close_bracket_rel) = s[i + 1..].find(']') {
                let close_bracket = i + 1 + close_bracket_rel;
                if bytes.get(close_bracket + 1) == Some(&b'(') {
                    if let Some(close_paren_rel) = s[close_bracket + 2..].find(')') {
                        let label = &s[i + 1..close_bracket];
                        result.push_str(label);
                        i = close_bracket + 2 + close_paren_rel + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        result.push(ch);
        i += ch.len_utf8();
    }
    result
}
