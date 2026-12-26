package yike

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/XueyuanPang-Google/yike2api-v2/internal/accounts"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/config"
)

const desktopUserAgent = "Yike/1.0.1.3167 (Windows NT 10.0; Win64; x64)"

type Client struct {
	cfg    *config.Config
	store  *accounts.Store
	http   *http.Client
	logger *slog.Logger

	mu       sync.Mutex
	models   []byte
	modelsAt time.Time
}

func NewClient(cfg *config.Config, store *accounts.Store, logger *slog.Logger) *Client {
	if logger == nil {
		logger = slog.Default()
	}
	return &Client{cfg: cfg, store: store, http: &http.Client{}, logger: logger}
}

type PooledResult struct {
	Response *http.Response
	Account  *accounts.Account
	BodyText string
}

func (c *Client) doRequest(ctx context.Context, account *accounts.Account, method, pathname string, body []byte, stream bool) (*http.Response, error) {
	var reader io.Reader
	if body != nil {
		reader = bytes.NewReader(body)
	}
	req, err := http.NewRequestWithContext(ctx, method, c.cfg.UpstreamBase+pathname, reader)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Cookie", fmt.Sprintf("x-auth-token=%s; x-auth-app=%s", account.Token, c.cfg.GatewayAppCode))
	req.Header.Set("x-auth-app", c.cfg.GatewayAppCode)
	req.Header.Set("User-Agent", desktopUserAgent)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if stream {
		req.Header.Set("Accept", "text/event-stream, application/json")
	} else {
		req.Header.Set("Accept", "application/json")
	}
	return c.http.Do(req)
}

// DoPooled tries accounts in LRU order, marking invalid/limited accounts.
func (c *Client) DoPooled(ctx context.Context, method, pathname string, body []byte, stream bool) (*PooledResult, error) {
	picked := c.store.Pick()
	if len(picked) == 0 {
		return nil, ErrLoginRequired
	}
	var last *PooledResult
	for i := range picked {
		account := picked[i]
		resp, err := c.doRequest(ctx, &account, method, pathname, body, stream)
		if err != nil {
			return nil, err
		}
		if resp.StatusCode == http.StatusUnauthorized || resp.StatusCode == http.StatusForbidden || resp.StatusCode == http.StatusTooManyRequests {
			text, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
			_ = resp.Body.Close()
			message := fmt.Sprintf("HTTP %d", resp.StatusCode)
			if resp.StatusCode == http.StatusTooManyRequests {
				_ = c.store.MarkLimited(account.ID, message)
			} else {
				_ = c.store.MarkInvalid(account.ID, message)
			}
			last = &PooledResult{Response: resp, Account: &account, BodyText: string(text)}
			continue
		}
		_ = c.store.MarkUsed(account.ID)
		return &PooledResult{Response: resp, Account: &account}, nil
	}
	return last, nil
}

func (c *Client) modelsPath() string {
	return filepath.Join(c.cfg.DataDir, "models.json")
}

func (c *Client) loadModelsFile() ([]byte, bool) {
	raw, err := os.ReadFile(c.modelsPath())
	if err != nil {
		return nil, false
	}
	var file struct {
		Data []any `json:"data"`
	}
	if json.Unmarshal(raw, &file) != nil || file.Data == nil {
		return nil, false
	}
	return raw, true
}

// NormalizeModels accepts the upstream shapes and returns an OpenAI list.
func NormalizeModels(raw []byte) ([]byte, error) {
	var value any
	if err := json.Unmarshal(raw, &value); err != nil {
		return nil, err
	}
	var rows []any
	switch v := value.(type) {
	case []any:
		rows = v
	case map[string]any:
		if data, ok := v["data"].([]any); ok {
			rows = data
		} else if models, ok := v["models"].([]any); ok {
			rows = models
		}
	}
	out := make([]any, 0, len(rows))
	for _, row := range rows {
		switch item := row.(type) {
		case string:
			out = append(out, map[string]any{"id": item, "object": "model", "created": 0, "owned_by": "seewo"})
		case map[string]any:
			id := firstNonEmpty(asString(item["id"]), asString(item["modelId"]), asString(item["model"]), asString(item["name"]))
			if id == "" {
				continue
			}
			entry := make(map[string]any, len(item)+4)
			for k, v := range item {
				entry[k] = v
			}
			entry["id"] = id
			if _, ok := entry["object"]; !ok {
				entry["object"] = "model"
			}
			if _, ok := entry["created"]; !ok {
				if createdAt, ok := entry["createdAt"]; ok {
					entry["created"] = createdAt
				} else {
					entry["created"] = 0
				}
			}
			if _, ok := entry["owned_by"]; !ok {
				entry["owned_by"] = firstNonEmpty(asString(entry["ownedBy"]), asString(entry["provider"]), "seewo")
			}
			out = append(out, entry)
		}
	}
	return json.Marshal(map[string]any{"object": "list", "data": out})
}

// ListModels returns the normalized model list, cached for 60 seconds.
func (c *Client) ListModels(ctx context.Context, refresh bool) ([]byte, error) {
	c.mu.Lock()
	if !refresh && c.models != nil && time.Since(c.modelsAt) < 60*time.Second {
		data := c.models
		c.mu.Unlock()
		return data, nil
	}
	c.mu.Unlock()

	ctx2, cancel := context.WithTimeout(ctx, 25*time.Second)
	defer cancel()
	res, err := c.DoPooled(ctx2, http.MethodGet, "/models", nil, false)
	if err != nil {
		if errors.Is(err, ErrLoginRequired) {
			return nil, err
		}
		if cached, ok := c.loadModelsFile(); ok {
			return cached, nil
		}
		return nil, err
	}
	if res == nil {
		return nil, fmt.Errorf("获取模型列表失败")
	}
	body, readErr := io.ReadAll(io.LimitReader(res.Response.Body, 4<<20))
	_ = res.Response.Body.Close()
	if readErr != nil {
		if cached, ok := c.loadModelsFile(); ok {
			return cached, nil
		}
		return nil, readErr
	}
	if res.Response.StatusCode != http.StatusOK {
		httpErr := &HTTPError{Status: res.Response.StatusCode, Body: string(body), Message: fmt.Sprintf("获取模型列表失败（HTTP %d）", res.Response.StatusCode)}
		if res.Response.StatusCode == http.StatusUnauthorized || res.Response.StatusCode == http.StatusForbidden {
			return nil, httpErr
		}
		if cached, ok := c.loadModelsFile(); ok {
			return cached, nil
		}
		return nil, httpErr
	}
	normalized, err := NormalizeModels(body)
	if err != nil {
		if cached, ok := c.loadModelsFile(); ok {
			return cached, nil
		}
		return nil, fmt.Errorf("模型列表返回了非 JSON 响应：%w", err)
	}
	c.mu.Lock()
	c.models = normalized
	c.modelsAt = time.Now()
	c.mu.Unlock()
	_ = os.WriteFile(c.modelsPath(), append(normalized, '\n'), 0o600)
	return normalized, nil
}

// DefaultModelID returns the configured default or the first upstream model.
func (c *Client) DefaultModelID(ctx context.Context) string {
	if c.cfg.DefaultModel != "" {
		return c.cfg.DefaultModel
	}
	data, err := c.ListModels(ctx, false)
	if err != nil {
		return ""
	}
	var file struct {
		Data []struct {
			ID string `json:"id"`
		} `json:"data"`
	}
	if json.Unmarshal(data, &file) != nil || len(file.Data) == 0 {
		return ""
	}
	return file.Data[0].ID
}
