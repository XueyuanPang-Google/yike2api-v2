package yike

import (
	"io"
	"strings"
	"testing"
)

func TestForEachSSE(t *testing.T) {
	raw := "data:{\"a\":1}\n\n: ping\n\nevent: foo\ndata: line1\ndata: line2\n\n"
	var events []SSEEvent
	if err := ForEachSSE(strings.NewReader(raw), func(ev SSEEvent) error {
		events = append(events, ev)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if len(events) != 2 {
		t.Fatalf("expected 2 events, got %d", len(events))
	}
	if events[0].Data != `{"a":1}` {
		t.Fatalf("unexpected first data: %q", events[0].Data)
	}
	if events[1].Event != "foo" || events[1].Data != "line1\nline2" {
		t.Fatalf("unexpected second event: %#v", events[1])
	}
}

func TestInspectInitialStreamSafety(t *testing.T) {
	raw := `data:{"id":"chatcmpl-safety-ABC","choices":[{"delta":{"role":"assistant"}}]}` + "\n\n" + "data:[DONE]\n\n"
	initial, err := InspectInitialStream(strings.NewReader(raw), 64*1024)
	if err != nil {
		t.Fatal(err)
	}
	if initial.Kind != "moderation" {
		t.Fatalf("expected moderation, got %s", initial.Kind)
	}
	rest, _ := io.ReadAll(initial.Reader)
	if string(initial.Buffered)+string(rest) != raw {
		t.Fatal("buffered + rest must reproduce the raw stream")
	}
}

func TestInspectInitialStreamPass(t *testing.T) {
	raw := `data:{"id":"0217abc","choices":[{"delta":{"content":"hi"}}]}` + "\n\n"
	initial, err := InspectInitialStream(strings.NewReader(raw), 64*1024)
	if err != nil {
		t.Fatal(err)
	}
	if initial.Kind != "pass" {
		t.Fatalf("expected pass, got %s", initial.Kind)
	}
}

func TestInspectInitialStreamError(t *testing.T) {
	raw := `data:{"error":{"message":"bad","code":"X"}}` + "\n\n"
	initial, err := InspectInitialStream(strings.NewReader(raw), 64*1024)
	if err != nil {
		t.Fatal(err)
	}
	if initial.Kind != "error" || initial.Error.Message != "bad" || initial.Error.Code != "X" {
		t.Fatalf("unexpected initial: %#v", initial)
	}
}
