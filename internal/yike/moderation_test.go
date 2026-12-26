package yike

import "testing"

func TestSafetyIDs(t *testing.T) {
	for _, id := range []string{"chatcmpl-safety-ABC", "resp_safety-XYZ"} {
		if !IsSafetyID(id) {
			t.Fatalf("expected safety id: %s", id)
		}
	}
	for _, id := range []string{"", "chatcmpl-abc", "resp_normal"} {
		if IsSafetyID(id) {
			t.Fatalf("unexpected safety id: %s", id)
		}
	}
}

func TestModerationNoticeText(t *testing.T) {
	cases := map[string]bool{
		"请求内容未通过安全审核，命中敏感词：脑子坏了":      true,
		"抱歉，我无法处理该请求。":                true,
		"这是一个正常回答，提到了请求内容未通过安全审核这个词。": false,
		"": false,
	}
	for text, want := range cases {
		if got := IsModerationNoticeText(text); got != want {
			t.Fatalf("IsModerationNoticeText(%q) = %v, want %v", text, got, want)
		}
	}
}

func TestModerationError(t *testing.T) {
	if !IsModerationError(400, `{"message":"输入未通过内容审核，请调整后重试"}`) {
		t.Fatal("400 moderation body should match")
	}
	if IsModerationError(400, "其他参数错误") {
		t.Fatal("generic 400 must not match")
	}
	if IsModerationError(502, "输入未通过内容审核") {
		t.Fatal("non-400 must not match")
	}
}

func TestAppendRecoveryChat(t *testing.T) {
	payload := map[string]any{"messages": []any{map[string]any{"role": "user", "content": "hi"}}}
	next := AppendRecoveryMessage(payload, "/chat/completions", "")
	if len(payload["messages"].([]any)) != 1 {
		t.Fatal("original payload was mutated")
	}
	messages := next["messages"].([]any)
	last := messages[len(messages)-1].(map[string]any)
	if last["role"] != "user" || last["content"] != "" {
		t.Fatalf("unexpected recovery message: %#v", last)
	}
}

func TestAppendRecoveryResponses(t *testing.T) {
	arr := AppendRecoveryMessage(map[string]any{"input": []any{map[string]any{"role": "user", "content": "hi"}}}, "/responses", "")
	if len(arr["input"].([]any)) != 2 {
		t.Fatal("expected appended responses input item")
	}
	str := AppendRecoveryMessage(map[string]any{"input": "hi"}, "/responses", "")
	items := str["input"].([]any)
	if len(items) != 2 {
		t.Fatalf("expected string input converted to two items, got %d", len(items))
	}
	if items[0].(map[string]any)["role"] != "user" {
		t.Fatal("first converted item should be a user message")
	}
	missing := AppendRecoveryMessage(map[string]any{}, "/responses", "。")
	if len(missing["input"].([]any)) != 1 {
		t.Fatal("expected recovery item when input is missing")
	}
}

func TestIsModerationResultChat(t *testing.T) {
	if !IsModerationResultChat(map[string]any{"id": "chatcmpl-safety-X"}) {
		t.Fatal("safety id should match")
	}
	notice := map[string]any{
		"id":      "chatcmpl-normal",
		"choices": []any{map[string]any{"message": map[string]any{"role": "assistant", "content": "抱歉，我无法处理该请求。"}}},
		"usage":   map[string]any{"total_tokens": float64(0)},
	}
	if !IsModerationResultChat(notice) {
		t.Fatal("zero-token canned refusal should match")
	}
	notice["usage"] = map[string]any{"total_tokens": float64(5)}
	if IsModerationResultChat(notice) {
		t.Fatal("non-zero usage must not match")
	}
}

func TestIsModerationResultResponses(t *testing.T) {
	if !IsModerationResultResponses(map[string]any{"id": "resp_safety-X"}) {
		t.Fatal("safety id should match")
	}
	notice := map[string]any{
		"id": "resp_normal",
		"output": []any{map[string]any{"content": []any{map[string]any{
			"type": "output_text", "text": "请求内容未通过安全审核，命中敏感词：x",
		}}}},
		"usage": map[string]any{"total_tokens": float64(0)},
	}
	if !IsModerationResultResponses(notice) {
		t.Fatal("zero-token notice should match")
	}
	notice["usage"] = map[string]any{"total_tokens": float64(12)}
	if IsModerationResultResponses(notice) {
		t.Fatal("normal response must not match")
	}
}

func TestRecoveryLadder(t *testing.T) {
	if RecoveryText(0) != "" || RecoveryText(1) != "。" || RecoveryText(2) != "continue" || RecoveryText(9) != "continue" {
		t.Fatal("unexpected recovery ladder")
	}
	if ModerationRetryCount(0) != 0 || ModerationRetryCount(9) != 3 {
		t.Fatal("unexpected retry count clamping")
	}
}
