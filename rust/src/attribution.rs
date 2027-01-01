//! Official Seewo Yike desktop model-call attribution headers.
//! Derived from 1.0.4.4243 app.asar (@easinote/contracts/model-call.js).

use std::sync::OnceLock;

use reqwest::header::HeaderMap;
use uuid::Uuid;

pub const MODEL_CALL_HEADERS: [(&str, &str); 8] = [
    ("conversationId", "X-Client-Conversation-Id"),
    ("runId", "X-Client-Run-Id"),
    ("runSource", "X-Client-Run-Source"),
    ("invocationId", "X-Client-Invocation-Id"),
    ("attemptId", "X-Client-Attempt-Id"),
    ("purpose", "X-Agent-Purpose"),
    ("rootRunId", "X-Root-Run-Id"),
    ("parentInvocationId", "X-Parent-Invocation-Id"),
];

pub const MODEL_CALL_PURPOSES: [&str; 9] = [
    "main",
    "compaction",
    "branch_summary",
    "subagent",
    "title",
    "creation_analysis",
    "memory",
    "session_organize",
    "connection_test",
];

fn process_conversation_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| Uuid::new_v4().to_string())
}

fn process_invocation_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| Uuid::new_v4().to_string())
}

pub fn is_model_call_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    let first = bytes[0];
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

#[derive(Debug, Clone)]
pub struct ModelCallContext {
    pub conversation_id: String,
    pub run_id: String,
    pub run_source: String,
    pub invocation_id: String,
    pub attempt_id: String,
    pub purpose: String,
    pub root_run_id: String,
    pub parent_invocation_id: Option<String>,
}

/// Build one valid desktop/main attribution context for a single upstream attempt.
pub fn create_model_call_context(purpose: &str, run_source: &str) -> ModelCallContext {
    let safe_purpose = if MODEL_CALL_PURPOSES.contains(&purpose) {
        purpose.to_string()
    } else {
        "main".to_string()
    };
    let safe_source = if run_source == "remote_h5" {
        "remote_h5".to_string()
    } else {
        "desktop".to_string()
    };
    let run_id = Uuid::new_v4().to_string();
    let parent_invocation_id = if safe_purpose == "title" {
        Some(process_invocation_id().to_string())
    } else {
        None
    };
    ModelCallContext {
        conversation_id: process_conversation_id().to_string(),
        root_run_id: run_id.clone(),
        run_id,
        run_source: safe_source,
        invocation_id: Uuid::new_v4().to_string(),
        attempt_id: Uuid::new_v4().to_string(),
        purpose: safe_purpose,
        parent_invocation_id,
    }
}

/// Apply attribution headers plus X-Session-ID (official 4243) and X-Client-Version.
pub fn apply(headers: &mut HeaderMap, client_version: &str) {
    let ctx = create_model_call_context("main", "desktop");
    for (field, header) in MODEL_CALL_HEADERS {
        let value = match field {
            "conversationId" => Some(ctx.conversation_id.as_str()),
            "runId" => Some(ctx.run_id.as_str()),
            "runSource" => Some(ctx.run_source.as_str()),
            "invocationId" => Some(ctx.invocation_id.as_str()),
            "attemptId" => Some(ctx.attempt_id.as_str()),
            "purpose" => Some(ctx.purpose.as_str()),
            "rootRunId" => Some(ctx.root_run_id.as_str()),
            "parentInvocationId" => ctx.parent_invocation_id.as_deref(),
            _ => None,
        };
        if let Some(v) = value {
            if is_model_call_id(v) {
                if let (Ok(name), Ok(val)) = (
                    reqwest::header::HeaderName::from_bytes(header.as_bytes()),
                    reqwest::header::HeaderValue::from_str(v),
                ) {
                    headers.insert(name, val);
                }
            }
        }
    }
    if let (Ok(name), Ok(val)) = (
        reqwest::header::HeaderName::from_bytes(b"X-Session-ID"),
        reqwest::header::HeaderValue::from_str(&ctx.conversation_id),
    ) {
        headers.insert(name, val);
    }
    if !client_version.is_empty() {
        if let (Ok(name), Ok(val)) = (
            reqwest::header::HeaderName::from_bytes(b"X-Client-Version"),
            reqwest::header::HeaderValue::from_str(client_version),
        ) {
            headers.insert(name, val);
        }
    }
}

pub fn validate_headers(headers: &HeaderMap) -> bool {
    let mut seen = 0usize;
    let mut conv = None;
    let mut run = None;
    let mut invocation = false;
    let mut attempt = false;
    let mut purpose = None;
    let mut run_source = None;
    let mut parent = false;
    let mut root_run = false;
    for (field, header) in MODEL_CALL_HEADERS {
        if let Some(value) = headers.get(header).and_then(|v| v.to_str().ok()) {
            if !is_model_call_id(value) {
                return false;
            }
            seen += 1;
            match field {
                "conversationId" => conv = Some(value),
                "runId" => run = Some(value),
                "invocationId" => invocation = true,
                "attemptId" => attempt = true,
                "purpose" => purpose = Some(value),
                "runSource" => run_source = Some(value),
                "parentInvocationId" => parent = true,
                "rootRunId" => root_run = true,
                _ => {}
            }
        }
    }
    if seen == 0 || !invocation || !attempt {
        return false;
    }
    let Some(purpose) = purpose else { return false };
    if !MODEL_CALL_PURPOSES.contains(&purpose) {
        return false;
    }
    if run.is_some() && conv.is_none() {
        return false;
    }
    if let Some(source) = run_source {
        if run.is_none() || !matches!(source, "desktop" | "remote_h5") {
            return false;
        }
    }
    if matches!(purpose, "main" | "subagent") && (conv.is_none() || run.is_none()) {
        return false;
    }
    if parent && !root_run {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_produces_valid_main_headers() {
        let mut headers = HeaderMap::new();
        apply(&mut headers, "1.0.4.4243");
        assert!(validate_headers(&headers));
        assert_eq!(
            headers.get("X-Client-Version").and_then(|v| v.to_str().ok()),
            Some("1.0.4.4243")
        );
        assert!(headers.get("X-Parent-Invocation-Id").is_none());
        assert_eq!(
            headers.get("X-Session-ID"),
            headers.get("X-Client-Conversation-Id")
        );
    }

    #[test]
    fn id_validation_matches_official_contract() {
        assert!(is_model_call_id("550e8400-e29b-41d4-a716-446655440000"));
        assert!(!is_model_call_id("bad value"));
        assert!(!is_model_call_id(""));
    }
}
