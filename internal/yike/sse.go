package yike

import (
	"bufio"
	"bytes"
	"encoding/json"
	"io"
	"strings"
)

type SSEEvent struct {
	Event string
	Data  string
}

// ForEachSSE calls fn for every event block; both `data:` and `data: ` work.
func ForEachSSE(r io.Reader, fn func(SSEEvent) error) error {
	reader := bufio.NewReaderSize(r, 64*1024)
	event := ""
	var data []string
	flush := func() error {
		if len(data) == 0 {
			event = ""
			return nil
		}
		name := event
		if name == "" {
			name = "message"
		}
		payload := strings.Join(data, "\n")
		event = ""
		data = nil
		return fn(SSEEvent{Event: name, Data: payload})
	}
	for {
		line, err := reader.ReadString('\n')
		if len(line) > 0 {
			line = strings.TrimRight(line, "\r\n")
			switch {
			case line == "":
				if ferr := flush(); ferr != nil {
					return ferr
				}
			case strings.HasPrefix(line, "event:"):
				event = strings.TrimSpace(strings.TrimPrefix(line, "event:"))
			case strings.HasPrefix(line, "data:"):
				v := strings.TrimPrefix(line, "data:")
				v = strings.TrimPrefix(v, " ")
				data = append(data, v)
			}
		}
		if err != nil {
			if err == io.EOF {
				return flush()
			}
			return err
		}
	}
}

func blockData(block string) string {
	var parts []string
	for _, line := range strings.Split(block, "\n") {
		line = strings.TrimSuffix(line, "\r")
		if strings.HasPrefix(line, "data:") {
			v := strings.TrimPrefix(line, "data:")
			v = strings.TrimPrefix(v, " ")
			parts = append(parts, v)
		}
	}
	return strings.Join(parts, "\n")
}

func safetyIDInSSEData(data string) bool {
	if data == "" || data == "[DONE]" {
		return false
	}
	var value map[string]any
	if err := json.Unmarshal([]byte(data), &value); err != nil {
		return false
	}
	if IsSafetyID(asString(value["id"])) {
		return true
	}
	if IsSafetyID(asString(asMap(value["response"])["id"])) {
		return true
	}
	if IsSafetyID(asString(asMap(value["item"])["id"])) {
		return true
	}
	return false
}

func sseErrorFromData(data string) (message string, code string, ok bool) {
	if data == "" || data == "[DONE]" {
		return "", "", false
	}
	var value map[string]any
	if err := json.Unmarshal([]byte(data), &value); err != nil {
		return "", "", false
	}
	if errValue, exists := value["error"]; exists && errValue != nil {
		if m, isMap := errValue.(map[string]any); isMap {
			msg := asString(m["message"])
			if msg == "" {
				msg = asString(m["code"])
			}
			if msg == "" {
				msg = "上游流式调用失败"
			}
			c := asString(m["code"])
			if c == "" {
				c = "YIKE_UPSTREAM_ERROR"
			}
			return msg, c, true
		}
		if s, isString := errValue.(string); isString && s != "" {
			return s, "YIKE_UPSTREAM_ERROR", true
		}
	}
	typ := asString(value["type"])
	if typ == "error" {
		msg := firstNonEmpty(asString(value["message"]), "上游流式调用失败")
		c := firstNonEmpty(asString(value["code"]), "YIKE_UPSTREAM_ERROR")
		return msg, c, true
	}
	if typ == "response.failed" {
		errObj := asMap(asMap(value["response"])["error"])
		msg := firstNonEmpty(asString(errObj["message"]), "上游响应失败")
		c := firstNonEmpty(asString(errObj["code"]), "YIKE_UPSTREAM_ERROR")
		return msg, c, true
	}
	return "", "", false
}

// InitialStream is the result of inspecting the head of an SSE response.
type InitialStream struct {
	Kind     string // pass, error, moderation
	Error    *UpstreamError
	Buffered []byte
	Reader   io.Reader
	Ended    bool
}

// InspectInitialStream reads until the first data-bearing SSE block. It keeps
// every consumed byte in Buffered and leaves Reader positioned after them.
func InspectInitialStream(r io.Reader, maxBytes int) (*InitialStream, error) {
	if maxBytes <= 0 {
		maxBytes = 64 * 1024
	}
	buf := make([]byte, 0, 4096)
	scan := 0
	tmp := make([]byte, 8192)
	ended := false
	for {
		for {
			idx := bytes.Index(buf[scan:], []byte("\n\n"))
			if idx < 0 {
				break
			}
			end := scan + idx
			block := string(buf[scan:end])
			scan = end + 2
			data := blockData(block)
			if data == "" {
				continue
			}
			if msg, code, ok := sseErrorFromData(data); ok {
				return &InitialStream{Kind: "error", Error: &UpstreamError{Message: msg, Code: code}, Buffered: buf, Reader: r}, nil
			}
			if safetyIDInSSEData(data) {
				return &InitialStream{Kind: "moderation", Buffered: buf, Reader: r}, nil
			}
			return &InitialStream{Kind: "pass", Buffered: buf, Reader: r}, nil
		}
		if ended || len(buf) >= maxBytes {
			return &InitialStream{Kind: "pass", Buffered: buf, Reader: r, Ended: ended}, nil
		}
		n, err := r.Read(tmp)
		if n > 0 {
			buf = append(buf, tmp[:n]...)
		}
		if err != nil {
			if err == io.EOF {
				ended = true
				continue
			}
			return nil, err
		}
	}
}
