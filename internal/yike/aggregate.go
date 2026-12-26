package yike

import (
	"encoding/json"
	"io"
	"sort"
	"strings"
	"time"

	"github.com/XueyuanPang-Google/yike2api-v2/internal/accounts"
)

type chatChunk struct {
	ID      string          `json:"id"`
	Model   string          `json:"model"`
	Created int64           `json:"created"`
	Usage   json.RawMessage `json:"usage"`
	Error   *struct {
		Message string `json:"message"`
		Code    string `json:"code"`
	} `json:"error"`
	Choices []struct {
		FinishReason *string `json:"finish_reason"`
		Delta        struct {
			Content          *string `json:"content"`
			ReasoningContent *string `json:"reasoning_content"`
			Reasoning        *string `json:"reasoning"`
			ToolCalls        []struct {
				Index    int    `json:"index"`
				ID       string `json:"id"`
				Type     string `json:"type"`
				Function struct {
					Name      string `json:"name"`
					Arguments string `json:"arguments"`
				} `json:"function"`
			} `json:"tool_calls"`
		} `json:"delta"`
	} `json:"choices"`
}

type toolAccumulator struct {
	id, typ, name, args string
}

// AggregateChat merges OpenAI chat.completion.chunk SSE events into one object.
func AggregateChat(r io.Reader, fallbackModel string) (map[string]any, error) {
	var id, model string
	model = fallbackModel
	var created int64
	var usageRaw json.RawMessage
	var finishReason string
	var content, reasoning strings.Builder
	calls := map[int]*toolAccumulator{}
	err := ForEachSSE(r, func(ev SSEEvent) error {
		if ev.Data == "" || ev.Data == "[DONE]" {
			return nil
		}
		var chunk chatChunk
		if err := json.Unmarshal([]byte(ev.Data), &chunk); err != nil {
			return nil
		}
		if chunk.Error != nil {
			msg := firstNonEmpty(chunk.Error.Message, chunk.Error.Code, "上游流式调用失败")
			return &UpstreamError{Message: msg, Code: firstNonEmpty(chunk.Error.Code, "YIKE_UPSTREAM_ERROR")}
		}
		if chunk.ID != "" {
			id = chunk.ID
		}
		if chunk.Model != "" {
			model = chunk.Model
		}
		if chunk.Created != 0 {
			created = chunk.Created
		}
		if len(chunk.Usage) > 0 && string(chunk.Usage) != "null" {
			usageRaw = chunk.Usage
		}
		if len(chunk.Choices) == 0 {
			return nil
		}
		choice := chunk.Choices[0]
		if choice.FinishReason != nil && *choice.FinishReason != "" {
			finishReason = *choice.FinishReason
		}
		if choice.Delta.Content != nil {
			content.WriteString(*choice.Delta.Content)
		}
		if choice.Delta.ReasoningContent != nil {
			reasoning.WriteString(*choice.Delta.ReasoningContent)
		}
		if choice.Delta.Reasoning != nil {
			reasoning.WriteString(*choice.Delta.Reasoning)
		}
		for _, call := range choice.Delta.ToolCalls {
			cur := calls[call.Index]
			if cur == nil {
				cur = &toolAccumulator{typ: "function"}
				calls[call.Index] = cur
			}
			if call.ID != "" {
				cur.id = call.ID
			}
			if call.Type != "" {
				cur.typ = call.Type
			}
			if call.Function.Name != "" {
				cur.name += call.Function.Name
			}
			if call.Function.Arguments != "" {
				cur.args += call.Function.Arguments
			}
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	if id == "" {
		id = "chatcmpl-" + accounts.NewUUID()
	}
	if created == 0 {
		created = time.Now().Unix()
	}
	message := map[string]any{"role": "assistant"}
	switch {
	case content.Len() > 0:
		message["content"] = content.String()
	case len(calls) > 0:
		message["content"] = nil
	default:
		message["content"] = ""
	}
	if reasoning.Len() > 0 {
		message["reasoning_content"] = reasoning.String()
	}
	if len(calls) > 0 {
		keys := make([]int, 0, len(calls))
		for key := range calls {
			keys = append(keys, key)
		}
		sort.Ints(keys)
		list := make([]any, 0, len(keys))
		for _, key := range keys {
			call := calls[key]
			callID := call.id
			if callID == "" {
				callID = "call_" + accounts.NewUUID()
			}
			list = append(list, map[string]any{
				"id": callID, "type": firstNonEmpty(call.typ, "function"),
				"function": map[string]any{"name": call.name, "arguments": call.args},
			})
		}
		message["tool_calls"] = list
	}
	if finishReason == "" {
		if len(calls) > 0 {
			finishReason = "tool_calls"
		} else {
			finishReason = "stop"
		}
	}
	result := map[string]any{
		"id": id, "object": "chat.completion", "created": created, "model": model,
		"choices": []any{map[string]any{
			"index": 0, "message": message, "logprobs": nil, "finish_reason": finishReason,
		}},
	}
	if len(usageRaw) > 0 {
		var usage any
		if json.Unmarshal(usageRaw, &usage) == nil {
			result["usage"] = usage
		}
	}
	return result, nil
}

// AggregateResponses returns the payload of the final response.completed event.
func AggregateResponses(r io.Reader) (map[string]any, error) {
	var completed map[string]any
	err := ForEachSSE(r, func(ev SSEEvent) error {
		if ev.Data == "" || ev.Data == "[DONE]" {
			return nil
		}
		var value map[string]any
		if err := json.Unmarshal([]byte(ev.Data), &value); err != nil {
			return nil
		}
		typ := asString(value["type"])
		if typ == "error" || value["error"] != nil {
			msg, code, _ := sseErrorFromData(ev.Data)
			return &UpstreamError{Message: firstNonEmpty(msg, "上游流式调用失败"), Code: firstNonEmpty(code, "YIKE_UPSTREAM_ERROR")}
		}
		switch typ {
		case "response.completed":
			if resp := asMap(value["response"]); resp != nil {
				completed = resp
			}
		case "response.failed":
			msg, code, _ := sseErrorFromData(ev.Data)
			return &UpstreamError{Message: firstNonEmpty(msg, "上游响应失败"), Code: firstNonEmpty(code, "YIKE_UPSTREAM_ERROR")}
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	if completed == nil {
		return nil, &UpstreamError{Message: "上游没有返回 response.completed 事件", Code: "YIKE_BAD_STREAM"}
	}
	return completed, nil
}
