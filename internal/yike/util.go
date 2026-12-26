package yike

import (
	"encoding/json"
	"strings"
)

func asMap(v any) map[string]any {
	m, _ := v.(map[string]any)
	return m
}

func asSlice(v any) []any {
	s, _ := v.([]any)
	return s
}

func asString(v any) string {
	s, _ := v.(string)
	return s
}

func firstNonEmpty(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}

// usageTotal reads usage.total_tokens from a JSON-decoded object.
func usageTotal(result map[string]any) (int, bool) {
	usage := asMap(result["usage"])
	if usage == nil {
		return 0, false
	}
	v, ok := usage["total_tokens"]
	if !ok {
		return 0, false
	}
	switch n := v.(type) {
	case float64:
		return int(n), true
	case json.Number:
		i, err := n.Int64()
		if err != nil {
			return 0, false
		}
		return int(i), true
	default:
		return 0, false
	}
}

func hasNonEmptyString(value any) bool {
	s, _ := value.(string)
	return strings.TrimSpace(s) != ""
}
