//! 上游安全拒答识别与重试阶梯，与 Go 版 `internal/yike/moderation.go` 对齐。
//!
//! 不使用正则表达式：4 条文案模式用等价的手写解析实现，避免额外依赖与体积。

use serde_json::{json, Map, Value};

/// 上游固定安全回答使用的 id 前缀。
pub const SAFETY_ID_PREFIXES: [&str; 2] = ["chatcmpl-safety-", "resp_safety-"];

/// 每次重试追加的最小 user 轮次：先空串，再句号，再 continue。
pub const RECOVERY_LADDER: [&str; 3] = ["", "。", "continue"];

const MODERATION_ERROR_PATTERNS: [&str; 3] = ["未通过内容审核", "未通过安全审核", "命中敏感词"];

/// Go regexp 的 `\s` 是 ASCII 空白类 [\t\n\f\r ]，这里保持一致。
fn is_go_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000C}')
}

pub fn is_safety_id(id: &str) -> bool {
    SAFETY_ID_PREFIXES.iter().any(|prefix| id.starts_with(prefix))
}

/// 判断一段文本是否是上游的固定安全拒答文案（长度按 Unicode 标量计数，<= 240）。
///
/// 等价于 Go 的 4 条正则：
/// - `^\s*请求内容未通过安全审核`
/// - `^\s*命中敏感词`
/// - `^\s*抱歉[，,]?\s*我无法处理该请求[。.!！]?\s*$`
/// - `^\s*抱歉[，,]?\s*(我无法|我不能)(处理|回答|协助|帮助)`
pub fn is_moderation_notice_text(text: &str) -> bool {
    if text.is_empty() || text.chars().count() > 240 {
        return false;
    }
    let trimmed = text.trim_start_matches(is_go_space);
    if trimmed.starts_with("请求内容未通过安全审核") || trimmed.starts_with("命中敏感词") {
        return true;
    }
    let Some(rest) = trimmed.strip_prefix("抱歉") else {
        return false;
    };
    let rest = rest
        .strip_prefix(|c| c == '，' || c == ',')
        .unwrap_or(rest);
    let rest = rest.trim_start_matches(is_go_space);
    // 模式 3：整句必须结束（允许末尾空白与一个可选标点）。
    if let Some(after) = rest.strip_prefix("我无法处理该请求") {
        let after = after
            .strip_prefix(|c| matches!(c, '。' | '.' | '!' | '！'))
            .unwrap_or(after);
        if after.trim_end_matches(is_go_space).is_empty() {
            return true;
        }
    }
    // 模式 4：以 (我无法|我不能)(处理|回答|协助|帮助) 开头即可。
    if let Some(after) = rest
        .strip_prefix("我无法")
        .or_else(|| rest.strip_prefix("我不能"))
    {
        if after.starts_with("处理")
            || after.starts_with("回答")
            || after.starts_with("协助")
            || after.starts_with("帮助")
        {
            return true;
        }
    }
    false
}

/// 400 且正文命中审核关键词，视为可重试的审核错误。
pub fn is_moderation_error(status: u16, text: &str) -> bool {
    status == 400
        && MODERATION_ERROR_PATTERNS
            .iter()
            .any(|pattern| text.contains(pattern))
}

/// 把配置的重试次数限制到阶梯长度内。
pub fn moderation_retry_count(configured: i32) -> usize {
    if configured <= 0 {
        return 0;
    }
    let max = RECOVERY_LADDER.len() as i32;
    if configured > max {
        max as usize
    } else {
        configured as usize
    }
}

/// 第 attempt 次重试（从 0 开始）追加的文本；越界取最后一档。
pub fn recovery_text(attempt: usize) -> &'static str {
    let idx = attempt.min(RECOVERY_LADDER.len() - 1);
    RECOVERY_LADDER[idx]
}

/// 返回 payload 的浅拷贝，并追加一条 user 恢复消息（不修改原 payload）。
///
/// chat：追加到 messages；responses：处理 input 为数组 / 字符串 / 缺失或其它类型。
pub fn append_recovery_message(
    payload: &Map<String, Value>,
    pathname: &str,
    text: &str,
) -> Map<String, Value> {
    let mut next = payload.clone();
    let item = json!({ "role": "user", "content": text });
    if pathname == "/responses" {
        let input = next.get("input").cloned();
        match input {
            Some(Value::Array(mut arr)) => {
                arr.push(item);
                next.insert("input".to_string(), Value::Array(arr));
            }
            Some(Value::String(s)) => {
                let converted = json!({
                    "role": "user",
                    "content": [{ "type": "input_text", "text": s }]
                });
                next.insert("input".to_string(), Value::Array(vec![converted, item]));
            }
            _ => {
                next.insert("input".to_string(), Value::Array(vec![item]));
            }
        }
        return next;
    }
    let messages = next.get("messages").cloned();
    match messages {
        Some(Value::Array(mut arr)) => {
            arr.push(item);
            next.insert("messages".to_string(), Value::Array(arr));
        }
        _ => {
            next.insert("messages".to_string(), Value::Array(vec![item]));
        }
    }
    next
}

/// 读取 result.usage.total_tokens：返回 (值, 字段是否存在且为数字)。
fn usage_total(result: &Map<String, Value>) -> (i64, bool) {
    let Some(Value::Object(usage)) = result.get("usage") else {
        return (0, false);
    };
    let Some(value) = usage.get("total_tokens") else {
        return (0, false);
    };
    match value {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                (i, true)
            } else if let Some(f) = n.as_f64() {
                (f as i64, true)
            } else {
                (0, false)
            }
        }
        _ => (0, false),
    }
}

fn has_non_empty_string(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

/// chat.completion 结果的审核判定：safety id，或固定拒答文案且 usage.total_tokens 为 0 / 缺失。
pub fn is_moderation_result_chat(result: &Map<String, Value>) -> bool {
    if is_safety_id(result.get("id").and_then(Value::as_str).unwrap_or("")) {
        return true;
    }
    let choices = match result.get("choices") {
        Some(Value::Array(choices)) if !choices.is_empty() => choices,
        _ => return false,
    };
    let Some(Value::Object(choice)) = choices.first() else {
        return false;
    };
    let Some(Value::Object(message)) = choice.get("message") else {
        return false;
    };
    let Some(Value::String(content)) = message.get("content") else {
        return false;
    };
    if has_non_empty_string(message.get("reasoning_content")) {
        return false;
    }
    if let Some(Value::Array(calls)) = message.get("tool_calls") {
        if !calls.is_empty() {
            return false;
        }
    }
    if !is_moderation_notice_text(content) {
        return false;
    }
    let (total, present) = usage_total(result);
    !present || total == 0
}

/// responses 结果的审核判定：safety id，或 output[].content[type=output_text].text 拼接后的固定拒答文案。
pub fn is_moderation_result_responses(result: &Map<String, Value>) -> bool {
    if is_safety_id(result.get("id").and_then(Value::as_str).unwrap_or("")) {
        return true;
    }
    let mut text = String::new();
    if let Some(Value::Array(output)) = result.get("output") {
        for item in output {
            let Value::Object(item_map) = item else {
                continue;
            };
            if let Some(Value::Array(content)) = item_map.get("content") {
                for part in content {
                    let Value::Object(part_map) = part else {
                        continue;
                    };
                    if part_map.get("type").and_then(Value::as_str) == Some("output_text") {
                        if let Some(t) = part_map.get("text").and_then(Value::as_str) {
                            text.push_str(t);
                        }
                    }
                }
            }
        }
    }
    if !is_moderation_notice_text(&text) {
        return false;
    }
    let (total, present) = usage_total(result);
    !present || total == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(m) => m,
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn safety_ids() {
        for id in ["chatcmpl-safety-ABC", "resp_safety-XYZ"] {
            assert!(is_safety_id(id), "expected safety id: {id}");
        }
        for id in ["", "chatcmpl-abc", "resp_normal"] {
            assert!(!is_safety_id(id), "unexpected safety id: {id}");
        }
    }

    #[test]
    fn notice_texts() {
        assert!(is_moderation_notice_text("请求内容未通过安全审核，命中敏感词：脑子坏了"));
        assert!(is_moderation_notice_text("  命中敏感词 abc"));
        assert!(is_moderation_notice_text("抱歉，我无法处理该请求。"));
        assert!(is_moderation_notice_text("抱歉,我无法处理该请求"));
        assert!(is_moderation_notice_text("抱歉 我无法处理该请求！  "));
        assert!(is_moderation_notice_text("抱歉，我不能回答这个问题"));
        assert!(is_moderation_notice_text("抱歉我无法协助"));
        assert!(is_moderation_notice_text("抱歉, 我不能帮助"));
        // 第 4 条模式只要求前缀，因此带后续内容也会命中（与 Go 正则一致）
        assert!(is_moderation_notice_text("抱歉，我无法处理该请求。但是可以聊聊别的"));
        assert!(is_moderation_notice_text("抱歉，我无法处理该请求。。"));
        assert!(!is_moderation_notice_text("抱歉，我无法提供更多帮助"));
        assert!(!is_moderation_notice_text("这是一个正常回答，提到了请求内容未通过安全审核这个词。"));
        assert!(!is_moderation_notice_text(""));
        assert!(!is_moderation_notice_text("抱歉，我无法"));
        assert!(!is_moderation_notice_text("   "));

        let exactly_240 = format!("请求内容未通过安全审核{}", "。".repeat(229));
        assert_eq!(exactly_240.chars().count(), 240);
        assert!(is_moderation_notice_text(&exactly_240));
        let too_long = format!("{exactly_240}。");
        assert_eq!(too_long.chars().count(), 241);
        assert!(!is_moderation_notice_text(&too_long));
    }

    #[test]
    fn moderation_errors() {
        assert!(is_moderation_error(400, r#"{"message":"输入未通过内容审核，请调整后重试"}"#));
        assert!(is_moderation_error(400, "未通过安全审核"));
        assert!(is_moderation_error(400, "命中敏感词"));
        assert!(!is_moderation_error(400, "其他参数错误"));
        assert!(!is_moderation_error(502, "输入未通过内容审核"));
    }

    #[test]
    fn recovery_ladder_and_count() {
        assert_eq!(recovery_text(0), "");
        assert_eq!(recovery_text(1), "。");
        assert_eq!(recovery_text(2), "continue");
        assert_eq!(recovery_text(9), "continue");
        assert_eq!(moderation_retry_count(0), 0);
        assert_eq!(moderation_retry_count(-3), 0);
        assert_eq!(moderation_retry_count(2), 2);
        assert_eq!(moderation_retry_count(9), 3);
    }

    #[test]
    fn append_recovery_chat() {
        let payload = map(json!({"messages": [{"role": "user", "content": "hi"}]}));
        let next = append_recovery_message(&payload, "/chat/completions", "");
        assert_eq!(payload["messages"].as_array().unwrap().len(), 1);
        let messages = next["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        let last = messages.last().unwrap();
        assert_eq!(last["role"], "user");
        assert_eq!(last["content"], "");

        let missing = append_recovery_message(&map(json!({})), "/chat/completions", "。");
        assert_eq!(missing["messages"].as_array().unwrap().len(), 1);
        assert_eq!(missing["messages"][0]["content"], "。");

        let null_messages = append_recovery_message(&map(json!({"messages": null})), "/chat/completions", "");
        assert_eq!(null_messages["messages"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn append_recovery_responses() {
        let arr = append_recovery_message(
            &map(json!({"input": [{"role": "user", "content": "hi"}]})),
            "/responses",
            "",
        );
        assert_eq!(arr["input"].as_array().unwrap().len(), 2);

        let str_input = append_recovery_message(&map(json!({"input": "hi"})), "/responses", "");
        let items = str_input["input"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["role"], "user");
        assert_eq!(items[0]["content"][0]["type"], "input_text");
        assert_eq!(items[0]["content"][0]["text"], "hi");
        assert_eq!(items[1]["content"], "");

        let missing = append_recovery_message(&map(json!({})), "/responses", "。");
        assert_eq!(missing["input"].as_array().unwrap().len(), 1);
        assert_eq!(missing["input"][0]["content"], "。");

        let other = append_recovery_message(&map(json!({"input": 42})), "/responses", "continue");
        assert_eq!(other["input"].as_array().unwrap().len(), 1);
        assert_eq!(other["input"][0]["content"], "continue");
    }

    #[test]
    fn moderation_result_chat() {
        assert!(is_moderation_result_chat(&map(json!({"id": "chatcmpl-safety-X"}))));

        let mut notice = map(json!({
            "id": "chatcmpl-normal",
            "choices": [{"message": {"role": "assistant", "content": "抱歉，我无法处理该请求。"}}],
            "usage": {"total_tokens": 0}
        }));
        assert!(is_moderation_result_chat(&notice));

        // usage 缺失也算 0
        let mut no_usage = notice.clone();
        no_usage.remove("usage");
        assert!(is_moderation_result_chat(&no_usage));

        notice["usage"] = json!({"total_tokens": 5});
        assert!(!is_moderation_result_chat(&notice));

        // 正常文案不命中
        let normal = map(json!({
            "id": "chatcmpl-normal",
            "choices": [{"message": {"role": "assistant", "content": "hello"}}]
        }));
        assert!(!is_moderation_result_chat(&normal));

        // 有 reasoning_content 或 tool_calls 时不命中
        let mut reasoning = map(json!({
            "id": "chatcmpl-normal",
            "choices": [{"message": {"role": "assistant", "content": "抱歉，我无法处理该请求。", "reasoning_content": "x"}}],
            "usage": {"total_tokens": 0}
        }));
        assert!(!is_moderation_result_chat(&reasoning));
        reasoning["choices"][0]["message"]["reasoning_content"] = json!("   ");
        reasoning["choices"][0]["message"]["tool_calls"] = json!([{"id": "call_1"}]);
        assert!(!is_moderation_result_chat(&reasoning));
        reasoning["choices"][0]["message"]["tool_calls"] = json!([]);
        assert!(is_moderation_result_chat(&reasoning));

        // content 为 null 不命中
        let null_content = map(json!({
            "id": "chatcmpl-normal",
            "choices": [{"message": {"role": "assistant", "content": null}}],
            "usage": {"total_tokens": 0}
        }));
        assert!(!is_moderation_result_chat(&null_content));
    }

    #[test]
    fn moderation_result_responses() {
        assert!(is_moderation_result_responses(&map(json!({"id": "resp_safety-X"}))));

        let mut notice = map(json!({
            "id": "resp_normal",
            "output": [{"content": [{"type": "output_text", "text": "请求内容未通过安全审核，命中敏感词：x"}]}],
            "usage": {"total_tokens": 0}
        }));
        assert!(is_moderation_result_responses(&notice));

        notice["usage"] = json!({"total_tokens": 12});
        assert!(!is_moderation_result_responses(&notice));

        let normal = map(json!({
            "id": "resp_normal",
            "output": [{"content": [{"type": "output_text", "text": "hello"}]}],
            "usage": {"total_tokens": 1}
        }));
        assert!(!is_moderation_result_responses(&normal));

        // 多段拼接后匹配
        let multi = map(json!({
            "id": "resp_normal",
            "output": [
                {"content": [{"type": "output_text", "text": "抱歉，"}]},
                {"content": [{"type": "reasoning", "text": "ignored"}, {"type": "output_text", "text": "我无法处理该请求。"}]}
            ]
        }));
        assert!(is_moderation_result_responses(&multi));
    }
}
