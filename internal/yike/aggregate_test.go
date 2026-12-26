package yike

import (
	"strings"
	"testing"
)

func TestAggregateChat(t *testing.T) {
	raw := strings.Join([]string{
		`data:{"id":"chatcmpl-1","model":"m","created":123,"choices":[{"delta":{"role":"assistant","reasoning_content":"think"}}]}`,
		`data:{"id":"chatcmpl-1","choices":[{"delta":{"content":"hel"}}]}`,
		`data:{"id":"chatcmpl-1","choices":[{"delta":{"content":"lo"}}]}`,
		`data:{"id":"chatcmpl-1","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"get_","arguments":"{\"a\":"}}]}}]}`,
		`data:{"id":"chatcmpl-1","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"time","arguments":"1}"}}]},"finish_reason":"tool_calls"}]}`,
		`data:{"id":"chatcmpl-1","choices":[],"usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}}`,
		`data:[DONE]`,
	}, "\n\n") + "\n\n"
	result, err := AggregateChat(strings.NewReader(raw), "fallback")
	if err != nil {
		t.Fatal(err)
	}
	if result["id"] != "chatcmpl-1" || result["model"] != "m" {
		t.Fatalf("unexpected header: %#v", result)
	}
	choice := result["choices"].([]any)[0].(map[string]any)
	if choice["finish_reason"] != "tool_calls" {
		t.Fatalf("unexpected finish_reason: %v", choice["finish_reason"])
	}
	message := choice["message"].(map[string]any)
	if message["content"] != "hello" || message["reasoning_content"] != "think" {
		t.Fatalf("unexpected message: %#v", message)
	}
	calls := message["tool_calls"].([]any)
	if len(calls) != 1 {
		t.Fatalf("expected one tool call, got %d", len(calls))
	}
	call := calls[0].(map[string]any)
	fn := call["function"].(map[string]any)
	if fn["name"] != "get_time" || fn["arguments"] != `{"a":1}` {
		t.Fatalf("unexpected tool call: %#v", call)
	}
	usage := result["usage"].(map[string]any)
	if usage["total_tokens"].(float64) != 3 {
		t.Fatalf("unexpected usage: %#v", usage)
	}
}

func TestAggregateChatError(t *testing.T) {
	raw := `data:{"error":{"message":"bad","code":"X"}}` + "\n\n"
	_, err := AggregateChat(strings.NewReader(raw), "")
	if err == nil {
		t.Fatal("expected upstream error")
	}
}

func TestAggregateResponses(t *testing.T) {
	raw := "event:response.completed\ndata:{\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"output\":[]}}\n\n"
	result, err := AggregateResponses(strings.NewReader(raw))
	if err != nil {
		t.Fatal(err)
	}
	if result["id"] != "resp_1" {
		t.Fatalf("unexpected response: %#v", result)
	}
}
