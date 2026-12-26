package yike

import (
	"regexp"
	"unicode/utf8"
)

// SafetyIDPrefixes are the ids the upstream uses for canned safety answers.
var SafetyIDPrefixes = []string{"chatcmpl-safety-", "resp_safety-"}

var noticePatterns = []*regexp.Regexp{
	regexp.MustCompile(`^\s*请求内容未通过安全审核`),
	regexp.MustCompile(`^\s*命中敏感词`),
	regexp.MustCompile(`^\s*抱歉[，,]?\s*我无法处理该请求[。.!！]?\s*$`),
	regexp.MustCompile(`^\s*抱歉[，,]?\s*(我无法|我不能)(处理|回答|协助|帮助)`),
}

var moderationErrorPattern = regexp.MustCompile(`未通过内容审核|未通过安全审核|命中敏感词`)

// RecoveryLadder is the minimal user turn appended on each retry: empty first,
// then punctuation, then an explicit nudge. Only the text changes, never history.
var RecoveryLadder = []string{"", "。", "continue"}

func IsSafetyID(id string) bool {
	for _, prefix := range SafetyIDPrefixes {
		if len(id) >= len(prefix) && id[:len(prefix)] == prefix {
			return true
		}
	}
	return false
}

func IsModerationNoticeText(text string) bool {
	if text == "" || utf8.RuneCountInString(text) > 240 {
		return false
	}
	for _, pattern := range noticePatterns {
		if pattern.MatchString(text) {
			return true
		}
	}
	return false
}

func IsModerationError(status int, text string) bool {
	return status == 400 && moderationErrorPattern.MatchString(text)
}

// ModerationRetryCount clamps the configured retry budget to the ladder size.
func ModerationRetryCount(configured int) int {
	if configured <= 0 {
		return 0
	}
	if configured > len(RecoveryLadder) {
		return len(RecoveryLadder)
	}
	return configured
}

func RecoveryText(attempt int) string {
	if attempt < 0 {
		attempt = 0
	}
	if attempt >= len(RecoveryLadder) {
		attempt = len(RecoveryLadder) - 1
	}
	return RecoveryLadder[attempt]
}

// AppendRecoveryMessage returns a copy of payload with one new user turn.
func AppendRecoveryMessage(payload map[string]any, pathname string, text string) map[string]any {
	next := make(map[string]any, len(payload)+1)
	for k, v := range payload {
		next[k] = v
	}
	item := map[string]any{"role": "user", "content": text}
	if pathname == "/responses" {
		switch input := next["input"].(type) {
		case []any:
			arr := make([]any, len(input), len(input)+1)
			copy(arr, input)
			next["input"] = append(arr, item)
		case string:
			next["input"] = []any{
				map[string]any{"role": "user", "content": []any{
					map[string]any{"type": "input_text", "text": input},
				}},
				item,
			}
		default:
			next["input"] = []any{item}
		}
		return next
	}
	if messages, ok := next["messages"].([]any); ok {
		arr := make([]any, len(messages), len(messages)+1)
		copy(arr, messages)
		next["messages"] = append(arr, item)
	} else {
		next["messages"] = []any{item}
	}
	return next
}

func IsModerationResultChat(result map[string]any) bool {
	if result == nil {
		return false
	}
	if IsSafetyID(asString(result["id"])) {
		return true
	}
	choices := asSlice(result["choices"])
	if len(choices) == 0 {
		return false
	}
	message := asMap(asMap(choices[0])["message"])
	if message == nil {
		return false
	}
	content, ok := message["content"].(string)
	if !ok {
		return false
	}
	if hasNonEmptyString(message["reasoning_content"]) {
		return false
	}
	if calls, ok := message["tool_calls"].([]any); ok && len(calls) > 0 {
		return false
	}
	if !IsModerationNoticeText(content) {
		return false
	}
	total, present := usageTotal(result)
	return !present || total == 0
}

func IsModerationResultResponses(result map[string]any) bool {
	if result == nil {
		return false
	}
	if IsSafetyID(asString(result["id"])) {
		return true
	}
	var text string
	for _, item := range asSlice(result["output"]) {
		for _, part := range asSlice(asMap(item)["content"]) {
			p := asMap(part)
			if asString(p["type"]) == "output_text" {
				text += asString(p["text"])
			}
		}
	}
	if !IsModerationNoticeText(text) {
		return false
	}
	total, present := usageTotal(result)
	return !present || total == 0
}
