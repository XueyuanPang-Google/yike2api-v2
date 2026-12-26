//! 非流式聚合：把上游 SSE 合并成 chat.completion 或 responses 的最终对象。
//! 与 Go 版 `internal/yike/aggregate.go` 对齐。

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::accounts::new_uuid;
use crate::first_non_empty;
use crate::sse::{sse_error_from_data, SseParser, UpstreamError};

#[derive(Debug, Default, Deserialize)]
struct ChunkError {
    #[serde(default, deserialize_with = "crate::null_to_default")]
    message: String,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    code: String,
}

#[derive(Debug, Default, Deserialize)]
struct ChatFunction {
    #[serde(default, deserialize_with = "crate::null_to_default")]
    name: String,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    arguments: String,
}

#[derive(Debug, Default, Deserialize)]
struct ChatToolCall {
    #[serde(default, deserialize_with = "crate::null_to_default")]
    index: i64,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    id: String,
    #[serde(default, rename = "type", deserialize_with = "crate::null_to_default")]
    typ: String,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    function: ChatFunction,
}

#[derive(Debug, Default, Deserialize)]
struct ChatDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    reasoning: Option<String>,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    tool_calls: Vec<ChatToolCall>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatChoice {
    #[serde(default)]
    finish_reason: Option<String>,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    delta: ChatDelta,
}

#[derive(Debug, Default, Deserialize)]
struct ChatChunk {
    #[serde(default, deserialize_with = "crate::null_to_default")]
    id: String,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    model: String,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    created: i64,
    #[serde(default)]
    usage: Option<Value>,
    #[serde(default)]
    error: Option<ChunkError>,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Default)]
struct ToolAcc {
    id: String,
    typ: String,
    name: String,
    args: String,
}

/// 把 chat.completion.chunk 事件流合并成一个 chat.completion 对象。
///
/// - content / reasoning_content / reasoning 顺序拼接；
/// - tool_calls 按 index 累加 name / arguments，id / type 以最后出现的非空值为准；
/// - id / model / created / usage / finish_reason 取最后出现的非空值；
/// - 任意 chunk 带 error 时返回 UpstreamError。
pub fn aggregate_chat(input: &[u8], fallback_model: &str) -> Result<Map<String, Value>, UpstreamError> {
    let mut id = String::new();
    let mut model = fallback_model.to_string();
    let mut created: i64 = 0;
    let mut usage: Option<Value> = None;
    let mut finish_reason = String::new();
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut calls: BTreeMap<i64, ToolAcc> = BTreeMap::new();

    let mut parser = SseParser::new();
    let mut events = parser.feed(input);
    events.extend(parser.finish());

    for event in &events {
        if event.data.is_empty() || event.data == "[DONE]" {
            continue;
        }
        let chunk: ChatChunk = match serde_json::from_str(&event.data) {
            Ok(chunk) => chunk,
            Err(_) => continue,
        };
        if let Some(err) = chunk.error {
            let message = first_non_empty(&[err.message.as_str(), err.code.as_str(), "上游流式调用失败"]);
            let code = first_non_empty(&[err.code.as_str(), "YIKE_UPSTREAM_ERROR"]);
            return Err(UpstreamError::new(message, code));
        }
        if !chunk.id.is_empty() {
            id = chunk.id;
        }
        if !chunk.model.is_empty() {
            model = chunk.model;
        }
        if chunk.created != 0 {
            created = chunk.created;
        }
        if let Some(value) = chunk.usage {
            if !value.is_null() {
                usage = Some(value);
            }
        }
        let Some(choice) = chunk.choices.into_iter().next() else {
            continue;
        };
        if let Some(reason) = choice.finish_reason {
            if !reason.is_empty() {
                finish_reason = reason;
            }
        }
        let delta = choice.delta;
        if let Some(text) = delta.content {
            content.push_str(&text);
        }
        if let Some(text) = delta.reasoning_content {
            reasoning.push_str(&text);
        }
        if let Some(text) = delta.reasoning {
            reasoning.push_str(&text);
        }
        for call in delta.tool_calls {
            let acc = calls.entry(call.index).or_insert_with(|| ToolAcc {
                typ: "function".to_string(),
                ..ToolAcc::default()
            });
            if !call.id.is_empty() {
                acc.id = call.id;
            }
            if !call.typ.is_empty() {
                acc.typ = call.typ;
            }
            if !call.function.name.is_empty() {
                acc.name.push_str(&call.function.name);
            }
            if !call.function.arguments.is_empty() {
                acc.args.push_str(&call.function.arguments);
            }
        }
    }

    if id.is_empty() {
        id = format!("chatcmpl-{}", new_uuid());
    }
    if created == 0 {
        created = chrono::Utc::now().timestamp();
    }
    let has_calls = !calls.is_empty();

    let mut message = Map::new();
    message.insert("role".to_string(), Value::String("assistant".to_string()));
    if !content.is_empty() {
        message.insert("content".to_string(), Value::String(content));
    } else if has_calls {
        message.insert("content".to_string(), Value::Null);
    } else {
        message.insert("content".to_string(), Value::String(String::new()));
    }
    if !reasoning.is_empty() {
        message.insert("reasoning_content".to_string(), Value::String(reasoning));
    }
    if has_calls {
        let mut list: Vec<Value> = Vec::with_capacity(calls.len());
        for (_, call) in calls {
            let call_id = if call.id.is_empty() {
                format!("call_{}", new_uuid())
            } else {
                call.id
            };
            let typ = if call.typ.is_empty() {
                "function".to_string()
            } else {
                call.typ
            };
            let mut function = Map::new();
            function.insert("name".to_string(), Value::String(call.name));
            function.insert("arguments".to_string(), Value::String(call.args));
            let mut entry = Map::new();
            entry.insert("id".to_string(), Value::String(call_id));
            entry.insert("type".to_string(), Value::String(typ));
            entry.insert("function".to_string(), Value::Object(function));
            list.push(Value::Object(entry));
        }
        message.insert("tool_calls".to_string(), Value::Array(list));
    }
    if finish_reason.is_empty() {
        finish_reason = if has_calls {
            "tool_calls".to_string()
        } else {
            "stop".to_string()
        };
    }

    let mut choice = Map::new();
    choice.insert("index".to_string(), Value::from(0));
    choice.insert("message".to_string(), Value::Object(message));
    choice.insert("logprobs".to_string(), Value::Null);
    choice.insert("finish_reason".to_string(), Value::String(finish_reason));

    let mut result = Map::new();
    result.insert("id".to_string(), Value::String(id));
    result.insert("object".to_string(), Value::String("chat.completion".to_string()));
    result.insert("created".to_string(), Value::from(created));
    result.insert("model".to_string(), Value::String(model));
    result.insert("choices".to_string(), Value::Array(vec![Value::Object(choice)]));
    if let Some(value) = usage {
        if !value.is_null() {
            result.insert("usage".to_string(), value);
        }
    }
    Ok(result)
}

/// 从 responses 事件流里取 `response.completed` 的 response 对象。
/// error / 顶层 error 字段 / response.failed 会返回 UpstreamError。
pub fn aggregate_responses(input: &[u8]) -> Result<Map<String, Value>, UpstreamError> {
    let mut completed: Option<Map<String, Value>> = None;
    let mut parser = SseParser::new();
    let mut events = parser.feed(input);
    events.extend(parser.finish());

    for event in &events {
        if event.data.is_empty() || event.data == "[DONE]" {
            continue;
        }
        let value: Value = match serde_json::from_str(&event.data) {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Value::Object(map) = value else {
            continue;
        };
        let typ = map.get("type").and_then(Value::as_str).unwrap_or("");
        let has_error = map.get("error").map(|v| !v.is_null()).unwrap_or(false);
        if typ == "error" || has_error {
            let (msg, code) = sse_error_from_data(&event.data).unwrap_or_default();
            let message = if msg.is_empty() { "上游流式调用失败".to_string() } else { msg };
            let code = if code.is_empty() { "YIKE_UPSTREAM_ERROR".to_string() } else { code };
            return Err(UpstreamError::new(message, code));
        }
        match typ {
            "response.completed" => {
                if let Some(Value::Object(response)) = map.get("response") {
                    completed = Some(response.clone());
                }
            }
            "response.failed" => {
                let (msg, code) = sse_error_from_data(&event.data).unwrap_or_default();
                let message = if msg.is_empty() { "上游响应失败".to_string() } else { msg };
                let code = if code.is_empty() { "YIKE_UPSTREAM_ERROR".to_string() } else { code };
                return Err(UpstreamError::new(message, code));
            }
            _ => {}
        }
    }

    match completed {
        Some(response) => Ok(response),
        None => Err(UpstreamError::new(
            "上游没有返回 response.completed 事件",
            "YIKE_BAD_STREAM",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aggregate_chat_merges_everything() {
        let raw = [
            r#"data:{"id":"chatcmpl-1","model":"m","created":123,"choices":[{"delta":{"role":"assistant","reasoning_content":"think"}}]}"#,
            r#"data:{"id":"chatcmpl-1","choices":[{"delta":{"content":"hel"}}]}"#,
            r#"data:{"id":"chatcmpl-1","choices":[{"delta":{"content":"lo"}}]}"#,
            r#"data:{"id":"chatcmpl-1","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"get_","arguments":"{\"a\":"}}]}}]}"#,
            r#"data:{"id":"chatcmpl-1","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"time","arguments":"1}"}}]},"finish_reason":"tool_calls"}]}"#,
            r#"data:{"id":"chatcmpl-1","choices":[],"usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}}"#,
            r#"data:[DONE]"#,
        ]
        .join("\n\n")
            + "\n\n";
        let result = aggregate_chat(raw.as_bytes(), "fallback").unwrap();
        assert_eq!(result["id"], "chatcmpl-1");
        assert_eq!(result["model"], "m");
        assert_eq!(result["object"], "chat.completion");
        assert_eq!(result["created"], 123);
        let choice = &result["choices"][0];
        assert_eq!(choice["finish_reason"], "tool_calls");
        assert_eq!(choice["logprobs"], Value::Null);
        let message = &choice["message"];
        assert_eq!(message["content"], "hello");
        assert_eq!(message["reasoning_content"], "think");
        let calls = message["tool_calls"].as_array().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["id"], "call_1");
        assert_eq!(calls[0]["type"], "function");
        assert_eq!(calls[0]["function"]["name"], "get_time");
        assert_eq!(calls[0]["function"]["arguments"], r#"{"a":1}"#);
        assert_eq!(result["usage"]["total_tokens"], 3);
    }

    #[test]
    fn aggregate_chat_tool_only_content_is_null_and_defaults() {
        let raw = concat!(
            "data:{\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"function\":{\"name\":\"b\",\"arguments\":\"2\"}},{\"index\":0,\"function\":{\"name\":\"a\",\"arguments\":\"1\"}}]}}]}\n\n",
            "data:{\"choices\":null,\"id\":null}\n\n",
            "data:{\"usage\":null}\n\n",
        );
        let result = aggregate_chat(raw.as_bytes(), "fallback").unwrap();
        assert_eq!(result["model"], "fallback");
        assert!(result["id"].as_str().unwrap().starts_with("chatcmpl-"));
        assert!(result["created"].as_i64().unwrap() > 0);
        assert!(result.get("usage").is_none());
        let choice = &result["choices"][0];
        assert_eq!(choice["finish_reason"], "tool_calls");
        let message = &choice["message"];
        assert_eq!(message["content"], Value::Null);
        let calls = message["tool_calls"].as_array().unwrap();
        assert_eq!(calls.len(), 2);
        // 按 index 升序输出
        assert_eq!(calls[0]["function"]["name"], "a");
        assert_eq!(calls[1]["function"]["name"], "b");
        // 缺失 id 时自动生成
        assert!(calls[0]["id"].as_str().unwrap().starts_with("call_"));
    }

    #[test]
    fn aggregate_chat_plain_text_defaults_to_stop_and_empty_content() {
        let raw = "data:{\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\ndata:[DONE]\n\n";
        let result = aggregate_chat(raw.as_bytes(), "m").unwrap();
        let choice = &result["choices"][0];
        assert_eq!(choice["finish_reason"], "stop");
        assert_eq!(choice["message"]["content"], "");
        assert!(choice["message"].get("tool_calls").is_none());
        assert!(choice["message"].get("reasoning_content").is_none());
    }

    #[test]
    fn aggregate_chat_error_chunk() {
        let raw = "data:{\"error\":{\"message\":\"bad\",\"code\":\"X\"}}\n\n";
        let err = aggregate_chat(raw.as_bytes(), "").unwrap_err();
        assert_eq!(err.message, "bad");
        assert_eq!(err.code, "X");

        let raw = "data:{\"error\":{}}\n\n";
        let err = aggregate_chat(raw.as_bytes(), "").unwrap_err();
        assert_eq!(err.message, "上游流式调用失败");
        assert_eq!(err.code, "YIKE_UPSTREAM_ERROR");

        // 非法 JSON / 非对象事件被忽略
        let raw = "data:not-json\n\ndata:[1,2]\n\n";
        let result = aggregate_chat(raw.as_bytes(), "m").unwrap();
        assert_eq!(result["model"], "m");
    }

    #[test]
    fn aggregate_chat_reasoning_alias_and_usage() {
        let raw = concat!(
            "data:{\"choices\":[{\"delta\":{\"reasoning\":\"A\"}}],\"usage\":{\"total_tokens\":7}}\n\n",
            "data:{\"choices\":[{\"delta\":{\"reasoning_content\":\"B\"}}],\"usage\":null}\n\n",
        );
        let result = aggregate_chat(raw.as_bytes(), "m").unwrap();
        assert_eq!(result["choices"][0]["message"]["reasoning_content"], "AB");
        assert_eq!(result["usage"]["total_tokens"], 7);
    }

    #[test]
    fn aggregate_responses_completed() {
        let raw = "event:response.completed\ndata:{\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"output\":[]}}\n\n";
        let result = aggregate_responses(raw.as_bytes()).unwrap();
        assert_eq!(result["id"], "resp_1");

        // 没有 completed 事件
        let err = aggregate_responses(b"data:{\"type\":\"response.created\"}\n\n").unwrap_err();
        assert_eq!(err.code, "YIKE_BAD_STREAM");
        assert_eq!(err.message, "上游没有返回 response.completed 事件");
    }

    #[test]
    fn aggregate_responses_errors() {
        let raw = "data:{\"type\":\"error\",\"message\":\"oops\",\"code\":\"E\"}\n\n";
        let err = aggregate_responses(raw.as_bytes()).unwrap_err();
        assert_eq!(err.message, "oops");
        assert_eq!(err.code, "E");

        let raw = "data:{\"error\":\"boom\"}\n\n";
        let err = aggregate_responses(raw.as_bytes()).unwrap_err();
        assert_eq!(err.message, "boom");
        assert_eq!(err.code, "YIKE_UPSTREAM_ERROR");

        let raw = "data:{\"type\":\"response.failed\",\"response\":{\"error\":{\"message\":\"failed\",\"code\":\"F\"}}}\n\n";
        let err = aggregate_responses(raw.as_bytes()).unwrap_err();
        assert_eq!(err.message, "failed");
        assert_eq!(err.code, "F");

        // 空的 error 字段：sseErrorFromData 无结果，使用默认文案
        let raw = "data:{\"error\":\"\"}\n\n";
        let err = aggregate_responses(raw.as_bytes()).unwrap_err();
        assert_eq!(err.message, "上游流式调用失败");
        assert_eq!(err.code, "YIKE_UPSTREAM_ERROR");
    }

    #[test]
    fn aggregate_responses_last_completed_wins_and_ignores_noise() {
        let raw = concat!(
            "data:not-json\n\n",
            "data:{\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\"}}\n\n",
            "data:{\"type\":\"response.completed\",\"response\":{\"id\":\"resp_2\"}}\n\n",
            "data:[DONE]\n\n",
        );
        let result = aggregate_responses(raw.as_bytes()).unwrap();
        assert_eq!(result["id"], "resp_2");
    }

    #[test]
    fn aggregate_chat_tolerates_null_and_ignores_bad_tool_calls() {
        let raw = concat!(
            "data:{\"id\":\"c1\",\"model\":null,\"choices\":[{\"delta\":{\"content\":null,\"tool_calls\":null}}],\"usage\":{\"total_tokens\":0}}\n\n",
            "data:{\"choices\":[{\"delta\":{\"tool_calls\":[\"bad\"]}}]}\n\n",
        );
        let result = aggregate_chat(raw.as_bytes(), "fallback").unwrap();
        assert_eq!(result["id"], "c1");
        assert_eq!(result["model"], "fallback");
        assert_eq!(result["choices"][0]["message"]["content"], "");
        assert_eq!(result["usage"], json!({"total_tokens": 0}));
    }
}
