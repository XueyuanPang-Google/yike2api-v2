// Package server exposes the OpenAI-compatible API and the local admin API.
package server

import (
	"crypto/subtle"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"strings"
	"time"

	"github.com/XueyuanPang-Google/yike2api-v2/internal/accounts"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/config"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/yike"
)

const (
	maxBody = 64 << 20
	Version = "0.2.0"
)

type Server struct {
	cfg      *config.Config
	store    *accounts.Store
	upstream *yike.Client
	login    *yike.LoginManager
	logger   *slog.Logger
	started  time.Time
}

func New(cfg *config.Config, store *accounts.Store, logger *slog.Logger) *Server {
	if logger == nil {
		logger = slog.Default()
	}
	return &Server{
		cfg: cfg, store: store, logger: logger, started: time.Now(),
		upstream: yike.NewClient(cfg, store, logger),
		login:    yike.NewLoginManager(cfg, store, logger),
	}
}

// Handler builds the full HTTP surface, including CORS and API-key gating.
func (s *Server) Handler() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /health", s.handleHealth)
	mux.HandleFunc("GET /api/status", s.handleStatus)
	mux.HandleFunc("GET /api/models", s.handleAPIModels)
	mux.HandleFunc("POST /api/login", s.handleLoginStart)
	mux.HandleFunc("GET /api/login/{id}", s.handleLoginView)
	mux.HandleFunc("DELETE /api/login/{id}", s.handleLoginCancel)
	mux.HandleFunc("GET /api/accounts", s.handleAccounts)
	mux.HandleFunc("DELETE /api/accounts/{id}", s.handleAccountDelete)
	mux.HandleFunc("POST /api/logout", s.handleLogout)
	mux.HandleFunc("POST /api/verify", s.handleVerify)
	mux.HandleFunc("POST /api/token", s.handleToken)
	mux.HandleFunc("GET /v1/models", s.handleV1Models)
	mux.HandleFunc("GET /v1/models/{id}", s.handleV1Model)
	mux.HandleFunc("POST /v1/chat/completions", func(w http.ResponseWriter, r *http.Request) {
		s.handleProxy(w, r, "/chat/completions", false)
	})
	mux.HandleFunc("POST /v1/responses", func(w http.ResponseWriter, r *http.Request) {
		s.handleProxy(w, r, "/responses", true)
	})
	mux.HandleFunc("POST /v1/embeddings", func(w http.ResponseWriter, r *http.Request) {
		s.writeOpenAIError(w, http.StatusNotFound, "希沃模型网关不支持 embeddings", "not_supported", "invalid_request_error")
	})
	mux.HandleFunc("/v1/", func(w http.ResponseWriter, r *http.Request) {
		s.writeOpenAIError(w, http.StatusNotFound, "未知接口 "+r.Method+" "+r.URL.Path, "not_found", "invalid_request_error")
	})
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.URL.Path != "/" {
			s.writeJSON(w, http.StatusNotFound, map[string]any{"error": "Not Found"})
			return
		}
		s.writeJSON(w, http.StatusOK, map[string]any{
			"name": "yike2api-v2", "version": Version, "api": "/v1", "health": "/health",
		})
	})

	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("access-control-allow-origin", "*")
		w.Header().Set("access-control-allow-headers", "authorization, content-type, x-api-key, openai-organization")
		w.Header().Set("access-control-allow-methods", "GET, POST, DELETE, OPTIONS")
		w.Header().Set("access-control-expose-headers", "x-ai-call-id, x-ai-request-id, x-request-id")
		if r.Method == http.MethodOptions {
			w.WriteHeader(http.StatusNoContent)
			return
		}
		if strings.HasPrefix(r.URL.Path, "/v1/") && !s.authorized(r) {
			s.writeOpenAIError(w, http.StatusUnauthorized, "本地 API Key 无效，请检查 Authorization 头", "invalid_api_key", "authentication_error")
			return
		}
		start := time.Now()
		mux.ServeHTTP(w, r)
		if strings.HasPrefix(r.URL.Path, "/v1/") {
			s.logger.Info("request", "method", r.Method, "path", r.URL.Path, "ms", time.Since(start).Milliseconds())
		}
	})
}

func (s *Server) authorized(r *http.Request) bool {
	if s.cfg.APIKey == "" {
		return true
	}
	key := ""
	if header := r.Header.Get("Authorization"); strings.HasPrefix(header, "Bearer ") {
		key = strings.TrimPrefix(header, "Bearer ")
	}
	if key == "" {
		key = r.Header.Get("x-api-key")
	}
	return subtle.ConstantTimeCompare([]byte(key), []byte(s.cfg.APIKey)) == 1
}

// Status returns the payload shared by /health, /api/status and mobile Status().
func (s *Server) Status() map[string]any {
	return s.statusPayload("")
}

func (s *Server) statusPayload(host string) map[string]any {
	list := s.store.List()
	var user any
	var savedAt any
	if len(list) > 0 {
		user = list[0]
		savedAt = list[0].CreatedAt
	}
	if host == "" {
		host = s.cfg.Addr()
	}
	var defaultModel any
	if s.cfg.DefaultModel != "" {
		defaultModel = s.cfg.DefaultModel
	}
	return map[string]any{
		"loggedIn": len(list) > 0, "user": user, "accounts": list,
		"accountCount": len(list), "savedAt": savedAt,
		"apiKeyConfigured": s.cfg.APIKey != "",
		"baseUrl":          fmt.Sprintf("http://%s/v1", host),
		"defaultModel":     defaultModel,
		"upstream":         s.cfg.UpstreamBase,
		"uptimeSeconds":    int(time.Since(s.started).Seconds()),
		"version":          Version,
	}
}

func (s *Server) writeJSON(w http.ResponseWriter, status int, value any) {
	w.Header().Set("content-type", "application/json; charset=utf-8")
	w.Header().Set("cache-control", "no-store")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(value)
}

func (s *Server) writeOpenAIError(w http.ResponseWriter, status int, message, code, typ string) {
	s.writeJSON(w, status, map[string]any{
		"error": map[string]any{"message": message, "type": typ, "code": code},
	})
}

func (s *Server) readBody(w http.ResponseWriter, r *http.Request, limit int64) ([]byte, error) {
	r.Body = http.MaxBytesReader(w, r.Body, limit)
	return io.ReadAll(r.Body)
}

func (s *Server) handleHealth(w http.ResponseWriter, r *http.Request) {
	payload := s.statusPayload(r.Host)
	payload["status"] = "ok"
	s.writeJSON(w, http.StatusOK, payload)
}

func (s *Server) handleStatus(w http.ResponseWriter, r *http.Request) {
	s.writeJSON(w, http.StatusOK, s.statusPayload(r.Host))
}

func (s *Server) handleAPIModels(w http.ResponseWriter, r *http.Request) {
	s.handleModels(w, r)
}

func (s *Server) handleV1Models(w http.ResponseWriter, r *http.Request) {
	s.handleModels(w, r)
}

func (s *Server) handleModels(w http.ResponseWriter, r *http.Request) {
	data, err := s.upstream.ListModels(r.Context(), r.URL.Query().Get("refresh") == "1")
	if err != nil {
		if errors.Is(err, yike.ErrLoginRequired) {
			s.writeOpenAIError(w, http.StatusUnauthorized, "尚未登录，请先在控制台扫码登录希沃账号", "yike_login_required", "authentication_error")
			return
		}
		var httpErr *yike.HTTPError
		if errors.As(err, &httpErr) && (httpErr.Status == http.StatusUnauthorized || httpErr.Status == http.StatusForbidden) {
			s.writeOpenAIError(w, http.StatusUnauthorized, "希沃登录状态无效或已过期，请重新扫码登录", "yike_token_invalid", "authentication_error")
			return
		}
		s.writeOpenAIError(w, http.StatusBadGateway, "获取模型列表失败："+err.Error(), "yike_upstream_error", "api_error")
		return
	}
	w.Header().Set("content-type", "application/json; charset=utf-8")
	w.Header().Set("cache-control", "no-store")
	w.WriteHeader(http.StatusOK)
	_, _ = w.Write(data)
}

func (s *Server) handleV1Model(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	data, err := s.upstream.ListModels(r.Context(), false)
	if err != nil {
		s.writeOpenAIError(w, http.StatusBadGateway, "获取模型失败："+err.Error(), "yike_upstream_error", "api_error")
		return
	}
	var list struct {
		Data []map[string]any `json:"data"`
	}
	if json.Unmarshal(data, &list) != nil {
		s.writeOpenAIError(w, http.StatusBadGateway, "获取模型失败", "yike_upstream_error", "api_error")
		return
	}
	for _, item := range list.Data {
		if modelID, _ := item["id"].(string); modelID == id {
			s.writeJSON(w, http.StatusOK, item)
			return
		}
	}
	s.writeOpenAIError(w, http.StatusNotFound, "模型 "+id+" 不存在", "model_not_found", "invalid_request_error")
}

func (s *Server) handleLoginStart(w http.ResponseWriter, r *http.Request) {
	view, err := s.login.Start(r.Context())
	if err != nil {
		s.writeJSON(w, http.StatusBadGateway, map[string]any{"error": "创建登录二维码失败：" + err.Error()})
		return
	}
	s.writeJSON(w, http.StatusOK, view)
}

func (s *Server) handleLoginView(w http.ResponseWriter, r *http.Request) {
	view, ok := s.login.View(r.PathValue("id"))
	if !ok {
		s.writeJSON(w, http.StatusNotFound, map[string]any{"error": "登录会话不存在或已过期"})
		return
	}
	s.writeJSON(w, http.StatusOK, view)
}

func (s *Server) handleLoginCancel(w http.ResponseWriter, r *http.Request) {
	s.login.Cancel(r.PathValue("id"))
	s.writeJSON(w, http.StatusOK, map[string]any{"ok": true})
}

func (s *Server) handleAccounts(w http.ResponseWriter, r *http.Request) {
	s.writeJSON(w, http.StatusOK, map[string]any{"accounts": s.store.List()})
}

func (s *Server) handleAccountDelete(w http.ResponseWriter, r *http.Request) {
	_ = s.store.Remove(r.PathValue("id"))
	s.writeJSON(w, http.StatusOK, map[string]any{"ok": true})
}

func (s *Server) handleLogout(w http.ResponseWriter, r *http.Request) {
	_ = s.store.Clear()
	s.writeJSON(w, http.StatusOK, map[string]any{"ok": true})
}

func (s *Server) handleVerify(w http.ResponseWriter, r *http.Request) {
	picked := s.store.Pick()
	if len(picked) == 0 {
		s.writeJSON(w, http.StatusUnauthorized, map[string]any{"error": "账号池为空"})
		return
	}
	user, err := yike.FetchUser(r.Context(), s.cfg, picked[0].Token)
	if err != nil {
		s.writeJSON(w, http.StatusUnauthorized, map[string]any{"error": err.Error()})
		return
	}
	_, _ = s.store.Upsert(picked[0].Token, user, "verify")
	s.writeJSON(w, http.StatusOK, map[string]any{"ok": true, "user": user})
}

func (s *Server) handleToken(w http.ResponseWriter, r *http.Request) {
	raw, err := s.readBody(w, r, 64<<10)
	if err != nil {
		s.writeJSON(w, http.StatusBadRequest, map[string]any{"error": "请求体必须是 {\"token\":\"...\"}"})
		return
	}
	var body struct {
		Token string `json:"token"`
	}
	if json.Unmarshal(raw, &body) != nil {
		s.writeJSON(w, http.StatusBadRequest, map[string]any{"error": "请求体必须是 {\"token\":\"...\"}"})
		return
	}
	body.Token = strings.TrimSpace(body.Token)
	if body.Token == "" {
		s.writeJSON(w, http.StatusBadRequest, map[string]any{"error": "token 不能为空"})
		return
	}
	user, err := yike.SaveToken(r.Context(), s.cfg, s.store, body.Token, "manual")
	if err != nil {
		s.writeJSON(w, http.StatusUnauthorized, map[string]any{"error": err.Error()})
		return
	}
	s.writeJSON(w, http.StatusOK, map[string]any{"ok": true, "user": user})
}

func mapUpstreamError(status int, text string) (int, string, string) {
	detail := strings.TrimSpace(text)
	var parsed map[string]any
	if json.Unmarshal([]byte(text), &parsed) == nil {
		if errValue, ok := parsed["error"]; ok {
			switch v := errValue.(type) {
			case map[string]any:
				if msg, ok := v["message"].(string); ok && msg != "" {
					detail = msg
				}
			case string:
				if v != "" {
					detail = v
				}
			}
		} else if msg, ok := parsed["message"].(string); ok && msg != "" {
			detail = msg
		}
	}
	switch {
	case status == http.StatusUnauthorized || status == http.StatusForbidden:
		msg := fmt.Sprintf("希沃登录状态无效或已过期（HTTP %d），请重新扫码登录。", status)
		if detail != "" {
			msg += "上游信息：" + detail
		}
		return status, msg, "yike_token_invalid"
	case status == http.StatusTooManyRequests:
		return status, "请求过于频繁或额度不足（HTTP 429）。" + detail, "yike_rate_limited"
	default:
		if status < 400 {
			status = http.StatusBadGateway
		}
		msg := fmt.Sprintf("希沃模型网关返回错误（HTTP %d）", status)
		if detail != "" {
			msg += "：" + detail
		}
		return status, msg, "yike_upstream_error"
	}
}

func (s *Server) handleProxy(w http.ResponseWriter, r *http.Request, pathname string, isResponses bool) {
	raw, err := s.readBody(w, r, maxBody)
	if err != nil {
		s.writeOpenAIError(w, http.StatusRequestEntityTooLarge, "请求体超过 64MB 限制", "invalid_json", "invalid_request_error")
		return
	}
	if len(raw) == 0 {
		s.writeOpenAIError(w, http.StatusBadRequest, "请求体不能为空", "invalid_json", "invalid_request_error")
		return
	}
	var payload map[string]any
	if err := json.Unmarshal(raw, &payload); err != nil || payload == nil {
		s.writeOpenAIError(w, http.StatusBadRequest, "请求体不是合法 JSON", "invalid_json", "invalid_request_error")
		return
	}
	model, _ := payload["model"].(string)
	if model == "" {
		if s.cfg.DefaultModel != "" {
			model = s.cfg.DefaultModel
		} else {
			model = s.upstream.DefaultModelID(r.Context())
		}
		if model != "" {
			payload["model"] = model
		}
	}
	if model == "" {
		s.writeOpenAIError(w, http.StatusBadRequest, "缺少 model 字段，且无法自动选择模型", "model_required", "invalid_request_error")
		return
	}
	clientStream, _ := payload["stream"].(bool)
	payload["stream"] = true

	maxRetries := yike.ModerationRetryCount(s.cfg.ModerationRetry)
	attempts := 0
	current := payload
	for {
		body, _ := json.Marshal(current)
		res, err := s.upstream.DoPooled(r.Context(), http.MethodPost, pathname, body, true)
		if err != nil {
			if errors.Is(err, yike.ErrLoginRequired) {
				s.writeOpenAIError(w, http.StatusUnauthorized, err.Error(), "yike_login_required", "authentication_error")
				return
			}
			s.writeOpenAIError(w, http.StatusBadGateway, "连接希沃模型网关失败："+err.Error(), "yike_network_error", "api_error")
			return
		}
		if res == nil {
			s.writeOpenAIError(w, http.StatusBadGateway, "连接希沃模型网关失败：无可用账号", "yike_network_error", "api_error")
			return
		}
		resp := res.Response
		if resp.StatusCode != http.StatusOK {
			text := res.BodyText
			if text == "" {
				b, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
				text = string(b)
			}
			_ = resp.Body.Close()
			if yike.IsModerationError(resp.StatusCode, text) && attempts < maxRetries {
				attempts++
				current = yike.AppendRecoveryMessage(payload, pathname, yike.RecoveryText(attempts-1))
				s.logger.Warn("moderation retry", "path", pathname, "attempt", attempts, "max", maxRetries)
				continue
			}
			status, msg, code := mapUpstreamError(resp.StatusCode, text)
			typ := "api_error"
			if resp.StatusCode == http.StatusUnauthorized {
				typ = "authentication_error"
			}
			s.writeOpenAIError(w, status, msg, code, typ)
			return
		}

		if clientStream {
			initial, err := yike.InspectInitialStream(resp.Body, 64*1024)
			if err != nil {
				_ = resp.Body.Close()
				s.writeOpenAIError(w, http.StatusBadGateway, "希沃模型网关调用失败："+err.Error(), "yike_stream_error", "api_error")
				return
			}
			if initial.Kind == "error" {
				_ = resp.Body.Close()
				s.writeOpenAIError(w, http.StatusBadGateway, "希沃模型网关调用失败："+initial.Error.Message, firstNonEmpty(initial.Error.Code, "yike_stream_error"), "api_error")
				return
			}
			if initial.Kind == "moderation" && attempts < maxRetries {
				_ = resp.Body.Close()
				attempts++
				current = yike.AppendRecoveryMessage(payload, pathname, yike.RecoveryText(attempts-1))
				s.logger.Warn("moderation retry", "path", pathname, "attempt", attempts, "max", maxRetries)
				continue
			}
			copyUpstreamHeaders(w, resp)
			w.WriteHeader(resp.StatusCode)
			flusher, _ := w.(http.Flusher)
			if len(initial.Buffered) > 0 {
				_, _ = w.Write(initial.Buffered)
				if flusher != nil {
					flusher.Flush()
				}
			}
			if !initial.Ended {
				buf := make([]byte, 32*1024)
				for {
					n, readErr := initial.Reader.Read(buf)
					if n > 0 {
						if _, writeErr := w.Write(buf[:n]); writeErr != nil {
							break
						}
						if flusher != nil {
							flusher.Flush()
						}
					}
					if readErr != nil {
						break
					}
				}
			}
			_ = resp.Body.Close()
			return
		}

		result, err := func() (map[string]any, error) {
			defer resp.Body.Close()
			if isResponses {
				return yike.AggregateResponses(resp.Body)
			}
			return yike.AggregateChat(resp.Body, model)
		}()
		if err != nil {
			code := "yike_stream_error"
			var upstreamErr *yike.UpstreamError
			if errors.As(err, &upstreamErr) && upstreamErr.Code != "" {
				code = upstreamErr.Code
			}
			s.writeOpenAIError(w, http.StatusBadGateway, "希沃模型网关调用失败："+err.Error(), code, "api_error")
			return
		}
		moderation := yike.IsModerationResultChat(result)
		if isResponses {
			moderation = yike.IsModerationResultResponses(result)
		}
		if moderation && attempts < maxRetries {
			attempts++
			current = yike.AppendRecoveryMessage(payload, pathname, yike.RecoveryText(attempts-1))
			s.logger.Warn("moderation retry", "path", pathname, "attempt", attempts, "max", maxRetries)
			continue
		}
		s.writeJSON(w, http.StatusOK, result)
		return
	}
}

func copyUpstreamHeaders(w http.ResponseWriter, resp *http.Response) {
	contentType := resp.Header.Get("Content-Type")
	if contentType == "" {
		contentType = "text/event-stream; charset=utf-8"
	}
	w.Header().Set("content-type", contentType)
	w.Header().Set("cache-control", "no-store")
	w.Header().Set("x-accel-buffering", "no")
	for _, name := range []string{"x-ai-call-id", "x-ai-request-id", "x-request-id", "x-apm-traceid"} {
		if value := resp.Header.Get(name); value != "" {
			w.Header().Set(name, value)
		}
	}
}

func firstNonEmpty(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}
