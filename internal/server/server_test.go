package server

import (
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/XueyuanPang-Google/yike2api-v2/internal/accounts"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/config"
)

func newTestServer(t *testing.T, upstream http.HandlerFunc) *httptest.Server {
	t.Helper()
	up := httptest.NewServer(upstream)
	cfg := config.Defaults()
	cfg.UpstreamBase = up.URL
	cfg.DataDir = t.TempDir()
	cfg.ModerationRetry = 2
	store, err := accounts.Open(cfg.DataDir)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := store.Upsert("test-token", &accounts.User{UID: "u1", NickName: "Test"}, "test"); err != nil {
		t.Fatal(err)
	}
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	srv := New(cfg, store, logger)
	ts := httptest.NewServer(srv.Handler())
	t.Cleanup(func() {
		ts.Close()
		up.Close()
	})
	return ts
}

const normalChatSSE = "data:{\"id\":\"chatcmpl-ok\",\"model\":\"m\",\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n" +
	"data:{\"id\":\"chatcmpl-ok\",\"choices\":[{\"delta\":{\"content\":\"2\"}}]}\n\n" +
	"data:{\"id\":\"chatcmpl-ok\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n" +
	"data:{\"id\":\"chatcmpl-ok\",\"choices\":[],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":1,\"total_tokens\":2}}\n\n" +
	"data:[DONE]\n\n"

const safetyChatSSE = "data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n" +
	"data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[{\"delta\":{\"content\":\"抱歉，我无法处理该请求。\"}}]}\n\n" +
	"data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n" +
	"data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[],\"usage\":{\"total_tokens\":0}}\n\n" +
	"data:[DONE]\n\n"

func decodeMessages(t *testing.T, r *http.Request) []any {
	t.Helper()
	raw, _ := io.ReadAll(r.Body)
	var payload map[string]any
	if err := json.Unmarshal(raw, &payload); err != nil {
		t.Fatal(err)
	}
	messages, _ := payload["messages"].([]any)
	return messages
}

func TestProxyRetriesModeration400(t *testing.T) {
	var calls atomic.Int32
	ts := newTestServer(t, func(w http.ResponseWriter, r *http.Request) {
		messages := decodeMessages(t, r)
		n := calls.Add(1)
		if n == 1 {
			w.Header().Set("content-type", "application/json")
			w.WriteHeader(http.StatusBadRequest)
			_, _ = w.Write([]byte(`{"message":"输入未通过内容审核，请调整后重试"}`))
			return
		}
		last := messages[len(messages)-1].(map[string]any)
		if last["role"] != "user" || last["content"] != "" {
			t.Errorf("expected empty user recovery message, got %#v", last)
		}
		w.Header().Set("content-type", "text/event-stream")
		_, _ = w.Write([]byte(normalChatSSE))
	})
	body := `{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}`
	resp, err := http.Post(ts.URL+"/v1/chat/completions", "application/json", strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	raw, _ := io.ReadAll(resp.Body)
	if resp.StatusCode != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", resp.StatusCode, raw)
	}
	var result map[string]any
	if err := json.Unmarshal(raw, &result); err != nil {
		t.Fatal(err)
	}
	choice := result["choices"].([]any)[0].(map[string]any)
	message := choice["message"].(map[string]any)
	if message["content"] != "2" {
		t.Fatalf("unexpected content: %#v", message)
	}
	if calls.Load() != 2 {
		t.Fatalf("expected 2 upstream calls, got %d", calls.Load())
	}
}

func TestProxyRetriesSafetyStream(t *testing.T) {
	var calls atomic.Int32
	ts := newTestServer(t, func(w http.ResponseWriter, r *http.Request) {
		messages := decodeMessages(t, r)
		n := calls.Add(1)
		w.Header().Set("content-type", "text/event-stream")
		if n == 1 {
			_, _ = w.Write([]byte(safetyChatSSE))
			return
		}
		last := messages[len(messages)-1].(map[string]any)
		if last["role"] != "user" || last["content"] != "" {
			t.Errorf("expected empty user recovery message, got %#v", last)
		}
		_, _ = w.Write([]byte(normalChatSSE))
	})
	body := `{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":true}`
	resp, err := http.Post(ts.URL+"/v1/chat/completions", "application/json", strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	raw, _ := io.ReadAll(resp.Body)
	if resp.StatusCode != http.StatusOK {
		t.Fatalf("expected 200, got %d", resp.StatusCode)
	}
	text := string(raw)
	if strings.Contains(text, "safety") || !strings.Contains(text, `"content":"2"`) {
		t.Fatalf("client should see the normal stream only: %s", text)
	}
	if calls.Load() != 2 {
		t.Fatalf("expected 2 upstream calls, got %d", calls.Load())
	}
}

func TestProxyNormalNoRetry(t *testing.T) {
	var calls atomic.Int32
	ts := newTestServer(t, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		w.Header().Set("content-type", "text/event-stream")
		_, _ = w.Write([]byte(normalChatSSE))
	})
	body := `{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}`
	resp, err := http.Post(ts.URL+"/v1/chat/completions", "application/json", strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		t.Fatalf("expected 200, got %d", resp.StatusCode)
	}
	if calls.Load() != 1 {
		t.Fatalf("expected 1 upstream call, got %d", calls.Load())
	}
}
