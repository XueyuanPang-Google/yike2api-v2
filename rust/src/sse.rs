//! SSE 解析与流首包检查，与 Go 版 `internal/yike/sse.go` 行为对齐。
//!
//! - 逐行增量解析 `event:` / `data:` 字段；支持 `data:` 后无空格、CRLF、多行 data、EOF 时冲刷未结束块。
//! - 首包检查在读到第一个非空 data 块时给出 pass / error / moderation，并保留所有已读字节。

use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::Value;

/// 上游流式错误（由 SSE data 里的 error / type=error / response.failed 解析而来）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamError {
    pub message: String,
    pub code: String,
}

impl UpstreamError {
    pub fn new(message: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: code.into(),
        }
    }
}

impl std::fmt::Display for UpstreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UpstreamError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

/// 增量 SSE 解析器。`feed` 返回本次新完成的事件，`finish` 在 EOF 时冲刷剩余行与未结束事件。
pub struct SseParser {
    pending: Vec<u8>,
    event: String,
    data: Vec<String>,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    pub fn new() -> Self {
        Self {
            pending: Vec::new(),
            event: String::new(),
            data: Vec::new(),
        }
    }

    /// 喂入一段字节，返回其中已经由空行结束的完整事件。
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.pending.extend_from_slice(chunk);
        let mut events = Vec::new();
        let mut line_start = 0usize;
        let mut i = 0usize;
        while i < self.pending.len() {
            if self.pending[i] == b'\n' {
                let mut line_end = i;
                if line_end > line_start && self.pending[line_end - 1] == b'\r' {
                    line_end -= 1;
                }
                let line = self.pending[line_start..line_end].to_vec();
                self.process_line(&line, &mut events);
                line_start = i + 1;
            }
            i += 1;
        }
        if line_start > 0 {
            self.pending.drain(..line_start);
        }
        events
    }

    /// EOF：处理最后一段没有换行符的行，并冲刷尚未以空行结束的事件。
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut events = Vec::new();
        if !self.pending.is_empty() {
            let mut line = std::mem::take(&mut self.pending);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.process_line(&line, &mut events);
        }
        self.flush(&mut events);
        events
    }

    fn process_line(&mut self, line: &[u8], events: &mut Vec<SseEvent>) {
        if line.is_empty() {
            self.flush(events);
            return;
        }
        if let Some(rest) = line.strip_prefix(b"event:") {
            self.event = String::from_utf8_lossy(rest).trim().to_string();
        } else if let Some(rest) = line.strip_prefix(b"data:") {
            // 与 Go 一致：仅去掉一个可选的前导空格，其余原样保留。
            let rest = rest.strip_prefix(b" ").unwrap_or(rest);
            self.data.push(String::from_utf8_lossy(rest).into_owned());
        }
        // 注释行（以 ':' 开头）与 id/retry 等字段忽略。
    }

    fn flush(&mut self, events: &mut Vec<SseEvent>) {
        if self.data.is_empty() {
            self.event.clear();
            return;
        }
        let event = if self.event.is_empty() {
            "message".to_string()
        } else {
            std::mem::take(&mut self.event)
        };
        self.event.clear();
        let data = self.data.join("\n");
        self.data.clear();
        events.push(SseEvent { event, data });
    }
}

/// 一次性解析全部字节（含 EOF 冲刷）。
pub fn parse_events(input: &[u8]) -> Vec<SseEvent> {
    let mut parser = SseParser::new();
    let mut events = parser.feed(input);
    events.extend(parser.finish());
    events
}

/// data 块里是否带 safety id（顶层 id / response.id / item.id）。
pub fn safety_id_in_sse_data(data: &str) -> bool {
    if data.is_empty() || data == "[DONE]" {
        return false;
    }
    let value: Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let Some(map) = value.as_object() else {
        return false;
    };
    let has_safety = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .map(crate::moderation::is_safety_id)
            .unwrap_or(false)
    };
    if has_safety(map.get("id")) {
        return true;
    }
    if has_safety(map.get("response").and_then(Value::as_object).and_then(|m| m.get("id"))) {
        return true;
    }
    if has_safety(map.get("item").and_then(Value::as_object).and_then(|m| m.get("id"))) {
        return true;
    }
    false
}

/// 从 data 块解析上游流式错误，返回 (message, code)。
pub fn sse_error_from_data(data: &str) -> Option<(String, String)> {
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let value: Value = serde_json::from_str(data).ok()?;
    let map = value.as_object()?;

    if let Some(err_value) = map.get("error") {
        if !err_value.is_null() {
            match err_value {
                Value::Object(err_map) => {
                    let mut msg = err_map
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if msg.is_empty() {
                        msg = err_map
                            .get("code")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                    }
                    if msg.is_empty() {
                        msg = "上游流式调用失败".to_string();
                    }
                    let mut code = err_map
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if code.is_empty() {
                        code = "YIKE_UPSTREAM_ERROR".to_string();
                    }
                    return Some((msg, code));
                }
                Value::String(s) if !s.is_empty() => {
                    return Some((s.clone(), "YIKE_UPSTREAM_ERROR".to_string()));
                }
                _ => {}
            }
        }
    }

    let typ = map.get("type").and_then(Value::as_str).unwrap_or("");
    if typ == "error" {
        let msg = {
            let v = map.get("message").and_then(Value::as_str).unwrap_or("");
            if v.is_empty() { "上游流式调用失败" } else { v }
        };
        let code = {
            let v = map.get("code").and_then(Value::as_str).unwrap_or("");
            if v.is_empty() { "YIKE_UPSTREAM_ERROR" } else { v }
        };
        return Some((msg.to_string(), code.to_string()));
    }
    if typ == "response.failed" {
        let err_obj = map
            .get("response")
            .and_then(Value::as_object)
            .and_then(|r| r.get("error"))
            .and_then(Value::as_object);
        let msg = err_obj
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("上游响应失败");
        let code = err_obj
            .and_then(|e| e.get("code"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("YIKE_UPSTREAM_ERROR");
        return Some((msg.to_string(), code.to_string()));
    }
    None
}

/// 首包检查结果类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitialKind {
    Pass,
    Error { message: String, code: String },
    Moderation,
}

#[derive(Debug, Clone)]
pub struct InitialStream {
    pub kind: InitialKind,
    /// 检查期间从流里读出的全部字节（含首块之后的字节），必须原样转发给客户端。
    pub buffered: Vec<u8>,
    /// 上游流是否已经结束（EOF）。
    pub ended: bool,
}

fn classify_events(events: Vec<SseEvent>) -> Option<InitialKind> {
    for event in events {
        let data = event.data;
        if data.is_empty() {
            continue;
        }
        // 与 Go 的 InspectInitialStream 一致：第一个非空 data 块即决定类型（"[DONE]" 也按 pass 处理）。
        if let Some((message, code)) = sse_error_from_data(&data) {
            return Some(InitialKind::Error { message, code });
        }
        if safety_id_in_sse_data(&data) {
            return Some(InitialKind::Moderation);
        }
        return Some(InitialKind::Pass);
    }
    None
}

/// 从字节流里读到第一个带非空 data 的 SSE 块为止。
///
/// - 返回的 `buffered` 是已从 `stream` 消费的全部字节，调用方应先把它发给客户端，再接上 `stream` 剩余部分。
/// - 若流在出现 data 块前结束（EOF），会用 `finish` 冲刷缓冲区后再判定，确保 EOF 时也扫描已缓冲数据。
/// - 若累计字节达到 `max_bytes` 仍没有 data 块，按 pass 返回（ended=false）。
pub async fn inspect_initial_stream<S, E>(
    stream: &mut S,
    max_bytes: usize,
) -> Result<InitialStream, String>
where
    S: futures_util::Stream<Item = Result<Bytes, E>> + Unpin + ?Sized,
    E: std::fmt::Display,
{
    let max_bytes = if max_bytes == 0 { 64 * 1024 } else { max_bytes };
    let mut parser = SseParser::new();
    let mut buffered: Vec<u8> = Vec::with_capacity(4096);
    let mut ended = false;
    loop {
        if ended {
            let events = parser.finish();
            let kind = classify_events(events).unwrap_or(InitialKind::Pass);
            return Ok(InitialStream { kind, buffered, ended: true });
        }
        if buffered.len() >= max_bytes {
            return Ok(InitialStream { kind: InitialKind::Pass, buffered, ended: false });
        }
        match stream.next().await {
            None => {
                ended = true;
            }
            Some(Err(e)) => return Err(e.to_string()),
            Some(Ok(chunk)) => {
                if chunk.is_empty() {
                    continue;
                }
                buffered.extend_from_slice(&chunk);
                let events = parser.feed(&chunk);
                if let Some(kind) = classify_events(events) {
                    return Ok(InitialStream { kind, buffered, ended: false });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk_stream(items: &[&str]) -> impl futures_util::Stream<Item = Result<Bytes, std::io::Error>> + Unpin {
        let chunks: Vec<Result<Bytes, std::io::Error>> = items
            .iter()
            .map(|s| Ok(Bytes::copy_from_slice(s.as_bytes())))
            .collect();
        futures_util::stream::iter(chunks)
    }

    #[test]
    fn parses_events_like_go() {
        let raw = "data:{\"a\":1}\n\n: ping\n\nevent: foo\ndata: line1\ndata: line2\n\n";
        let events = parse_events(raw.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event, "message");
        assert_eq!(events[0].data, "{\"a\":1}");
        assert_eq!(events[1].event, "foo");
        assert_eq!(events[1].data, "line1\nline2");
    }

    #[test]
    fn supports_crlf_and_no_space_and_eof_flush() {
        let raw = "event: custom\r\ndata:{\"x\":1}\r\n\r\ndata: tail";
        let events = parse_events(raw.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event, "custom");
        assert_eq!(events[0].data, "{\"x\":1}");
        assert_eq!(events[1].event, "message");
        assert_eq!(events[1].data, "tail");
    }

    #[test]
    fn incremental_feed_matches_full_parse() {
        let raw = "data: a\n\ndata: b\ndata: c\r\n\r\ndata:[DONE]\n\n";
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for b in raw.as_bytes() {
            events.extend(parser.feed(std::slice::from_ref(b)));
        }
        events.extend(parser.finish());
        let datas: Vec<String> = events.into_iter().map(|e| e.data).collect();
        assert_eq!(datas, vec!["a".to_string(), "b\nc".to_string(), "[DONE]".to_string()]);
    }

    #[test]
    fn data_line_keeps_extra_spaces_and_empty_event_clears_name() {
        let events = parse_events(b"event: x\n\n\ndata:  two\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event, "message");
        assert_eq!(events[0].data, " two");
    }

    #[test]
    fn safety_id_detection() {
        assert!(safety_id_in_sse_data(r#"{"id":"chatcmpl-safety-1"}"#));
        assert!(safety_id_in_sse_data(r#"{"response":{"id":"resp_safety-2"}}"#));
        assert!(safety_id_in_sse_data(r#"{"item":{"id":"resp_safety-3"}}"#));
        assert!(!safety_id_in_sse_data(r#"{"id":"chatcmpl-1"}"#));
        assert!(!safety_id_in_sse_data("[DONE]"));
        assert!(!safety_id_in_sse_data("not json"));
        assert!(!safety_id_in_sse_data(""));
    }

    #[test]
    fn error_extraction() {
        assert_eq!(
            sse_error_from_data(r#"{"error":{"message":"bad","code":"X"}}"#),
            Some(("bad".to_string(), "X".to_string()))
        );
        assert_eq!(
            sse_error_from_data(r#"{"error":{"code":"ONLY_CODE"}}"#),
            Some(("ONLY_CODE".to_string(), "ONLY_CODE".to_string()))
        );
        assert_eq!(
            sse_error_from_data(r#"{"error":{}}"#),
            Some(("上游流式调用失败".to_string(), "YIKE_UPSTREAM_ERROR".to_string()))
        );
        assert_eq!(
            sse_error_from_data(r#"{"error":"boom"}"#),
            Some(("boom".to_string(), "YIKE_UPSTREAM_ERROR".to_string()))
        );
        assert_eq!(
            sse_error_from_data(r#"{"type":"error","message":"oops","code":"E1"}"#),
            Some(("oops".to_string(), "E1".to_string()))
        );
        assert_eq!(
            sse_error_from_data(r#"{"type":"error"}"#),
            Some(("上游流式调用失败".to_string(), "YIKE_UPSTREAM_ERROR".to_string()))
        );
        assert_eq!(
            sse_error_from_data(r#"{"type":"response.failed","response":{"error":{"message":"failed","code":"F"}}}"#),
            Some(("failed".to_string(), "F".to_string()))
        );
        assert_eq!(
            sse_error_from_data(r#"{"type":"response.failed","response":{}}"#),
            Some(("上游响应失败".to_string(), "YIKE_UPSTREAM_ERROR".to_string()))
        );
        assert_eq!(sse_error_from_data(r#"{"type":"response.completed"}"#), None);
        assert_eq!(sse_error_from_data(r#"{"error":null}"#), None);
        assert_eq!(sse_error_from_data("[DONE]"), None);
        assert_eq!(sse_error_from_data(""), None);
        assert_eq!(sse_error_from_data("oops"), None);
    }

    #[tokio::test]
    async fn inspect_safety_and_replay_buffered_plus_rest() {
        let first = "data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n";
        let second = "data:[DONE]\n\n";
        let raw = format!("{first}{second}");
        let mut stream = chunk_stream(&[first, second]);
        let initial = inspect_initial_stream(&mut stream, 64 * 1024).await.unwrap();
        assert_eq!(initial.kind, InitialKind::Moderation);
        assert!(!initial.ended);
        let mut rest = Vec::new();
        while let Some(item) = stream.next().await {
            rest.extend_from_slice(&item.unwrap());
        }
        let mut replayed = initial.buffered.clone();
        replayed.extend_from_slice(&rest);
        assert_eq!(replayed, raw.as_bytes());
    }

    #[tokio::test]
    async fn inspect_pass_error_and_partial_chunk() {
        // 第一块只含不完整块，第二块补全 -> 仍能判定 pass，且 buffered 包含两块全部字节
        let mut stream = chunk_stream(&["data:{\"id\":\"ok\"", ",\"choices\":[]}\n\n"]);
        let initial = inspect_initial_stream(&mut stream, 64 * 1024).await.unwrap();
        assert_eq!(initial.kind, InitialKind::Pass);
        assert_eq!(initial.buffered, b"data:{\"id\":\"ok\",\"choices\":[]}\n\n");

        let mut stream = chunk_stream(&["data:{\"error\":{\"message\":\"bad\",\"code\":\"X\"}}\n\n"]);
        let initial = inspect_initial_stream(&mut stream, 64 * 1024).await.unwrap();
        assert_eq!(
            initial.kind,
            InitialKind::Error { message: "bad".to_string(), code: "X".to_string() }
        );

        // 无数据块的注释帧被跳过
        let mut stream = chunk_stream(&[": ping\n\n", "data:{\"id\":\"ok\"}\n\n"]);
        let initial = inspect_initial_stream(&mut stream, 64 * 1024).await.unwrap();
        assert_eq!(initial.kind, InitialKind::Pass);
        assert_eq!(initial.buffered, b": ping\n\ndata:{\"id\":\"ok\"}\n\n");
    }

    #[tokio::test]
    async fn inspect_crlf_and_eof_flush() {
        // CRLF 块边界
        let raw = "data:{\"id\":\"chatcmpl-safety-1\"}\r\n\r\ndata:[DONE]\r\n\r\n";
        let mut stream = chunk_stream(&[raw]);
        let initial = inspect_initial_stream(&mut stream, 64 * 1024).await.unwrap();
        assert_eq!(initial.kind, InitialKind::Moderation);

        // EOF 时没有空行结尾：finish 冲刷后仍能识别 safety id
        let mut stream = chunk_stream(&["data:{\"id\":\"resp_safety-9\"}"]);
        let initial = inspect_initial_stream(&mut stream, 64 * 1024).await.unwrap();
        assert_eq!(initial.kind, InitialKind::Moderation);
        assert!(initial.ended);
        assert_eq!(initial.buffered, b"data:{\"id\":\"resp_safety-9\"}");

        // EOF 且没有数据块 -> pass + ended
        let mut stream = chunk_stream(&[": keepalive\n\n"]);
        let initial = inspect_initial_stream(&mut stream, 64 * 1024).await.unwrap();
        assert_eq!(initial.kind, InitialKind::Pass);
        assert!(initial.ended);
    }

    #[tokio::test]
    async fn inspect_max_bytes_without_data_block_passes() {
        let big = "x".repeat(200);
        let mut stream = chunk_stream(&[&big, &big]);
        let initial = inspect_initial_stream(&mut stream, 100).await.unwrap();
        assert_eq!(initial.kind, InitialKind::Pass);
        assert!(!initial.ended);
        assert_eq!(initial.buffered.len(), 200);
    }
}
