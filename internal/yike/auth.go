package yike

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/cookiejar"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/XueyuanPang-Google/yike2api-v2/internal/accounts"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/config"
)

const (
	qrTTL         = 3 * time.Minute
	pollTimeout   = 75 * time.Second
	createTimeout = 20 * time.Second
)

type QRSession struct {
	QRKey  string
	QRData string
	client *http.Client
}

type QRPollResult struct {
	Status  int
	Message string
	Token   string
}

func newJarClient() *http.Client {
	jar, _ := cookiejar.New(nil)
	return &http.Client{Jar: jar}
}

// CreateQRSession requests a login QR from the Seewo identity service.
func CreateQRSession(ctx context.Context, cfg *config.Config) (*QRSession, error) {
	client := newJarClient()
	endpoint := cfg.IdentityOrigin + "/scan/qrcode?oriSys=" + url.QueryEscape(cfg.AuthAppCode) + "&type=text"
	ctx, cancel := context.WithTimeout(ctx, createTimeout)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Accept", "application/json")
	resp, err := client.Do(req)
	if err != nil {
		return nil, fmt.Errorf("获取登录二维码失败：%w", err)
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return nil, err
	}
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("获取登录二维码失败（HTTP %d）", resp.StatusCode)
	}
	var payload struct {
		Data  string `json:"data"`
		QRKey string `json:"qrkey"`
	}
	if err := json.Unmarshal(body, &payload); err != nil {
		return nil, fmt.Errorf("登录二维码响应格式异常：%w", err)
	}
	if payload.Data == "" || payload.QRKey == "" {
		return nil, fmt.Errorf("登录二维码响应格式异常")
	}
	return &QRSession{QRKey: payload.QRKey, QRData: payload.Data, client: client}, nil
}

// PollQR performs one long-poll against the QR status endpoint.
func PollQR(ctx context.Context, cfg *config.Config, session *QRSession) (QRPollResult, error) {
	ctx, cancel := context.WithTimeout(ctx, pollTimeout)
	defer cancel()
	endpoint := cfg.IdentityOrigin + "/scan/pcCheckQrcode?type=long"
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return QRPollResult{}, err
	}
	req.Header.Set("Accept", "application/json")
	req.AddCookie(&http.Cookie{Name: "qrkey", Value: session.QRKey})
	resp, err := session.client.Do(req)
	if err != nil {
		return QRPollResult{}, fmt.Errorf("轮询扫码状态失败：%w", err)
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return QRPollResult{}, err
	}
	if resp.StatusCode >= 400 {
		return QRPollResult{}, fmt.Errorf("轮询扫码状态失败（HTTP %d）", resp.StatusCode)
	}
	var payload struct {
		Data struct {
			StatusCode int    `json:"statusCode"`
			Message    string `json:"message"`
			Token      string `json:"token"`
		} `json:"data"`
	}
	if err := json.Unmarshal(body, &payload); err != nil {
		return QRPollResult{}, fmt.Errorf("扫码状态响应格式异常：%w", err)
	}
	code := payload.Data.StatusCode
	if code == 0 {
		code = resp.StatusCode
	}
	return QRPollResult{Status: code, Message: payload.Data.Message, Token: payload.Data.Token}, nil
}

// FetchUser validates an x-auth-token and returns the Seewo profile.
func FetchUser(ctx context.Context, cfg *config.Config, token string) (*accounts.User, error) {
	ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	endpoint := cfg.ServiceOrigin + "/api/v1/auth/users/info"
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Cookie", fmt.Sprintf("x-token=%s; x-auth-token=%s; x-auth-app=%s", token, token, cfg.AuthAppCode))
	req.Header.Set("x-auth-app", cfg.AuthAppCode)
	req.Header.Set("x-auth-token", token)
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, fmt.Errorf("校验登录状态失败：%w", err)
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return nil, err
	}
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("校验登录状态失败（HTTP %d）", resp.StatusCode)
	}
	var payload map[string]any
	if err := json.Unmarshal(body, &payload); err != nil {
		return nil, fmt.Errorf("用户信息响应格式异常：%w", err)
	}
	code := -1
	if v, ok := payload["error_code"].(float64); ok {
		code = int(v)
	} else if v, ok := payload["errorCode"].(float64); ok {
		code = int(v)
	}
	if code != -1 && code != 0 {
		if code == 4001 || code == 4011 {
			return nil, fmt.Errorf("登录已失效")
		}
		return nil, fmt.Errorf("业务错误 %d", code)
	}
	data := asMap(payload["data"])
	if data == nil {
		return nil, fmt.Errorf("用户信息响应格式异常")
	}
	uid := asString(data["uid"])
	if uid == "" {
		if n, ok := data["uid"].(float64); ok {
			uid = strconv.FormatInt(int64(n), 10)
		}
	}
	if uid == "" {
		return nil, fmt.Errorf("用户信息响应格式异常")
	}
	return &accounts.User{
		UID:         uid,
		NickName:    firstNonEmpty(asString(data["nickName"]), asString(data["realName"]), asString(data["username"])),
		RealName:    asString(data["realName"]),
		UnitName:    asString(data["unitName"]),
		StageName:   asString(data["stageName"]),
		SubjectName: asString(data["subjectName"]),
		PhotoURL:    asString(data["photoUrl"]),
	}, nil
}

// SaveToken validates the token, fetches the profile and upserts the account.
func SaveToken(ctx context.Context, cfg *config.Config, store *accounts.Store, token, source string) (*accounts.User, error) {
	if err := accounts.ValidateToken(token); err != nil {
		return nil, err
	}
	user, err := FetchUser(ctx, cfg, token)
	if err != nil {
		return nil, err
	}
	if _, err := store.Upsert(token, user, source); err != nil {
		return nil, err
	}
	return user, nil
}

type LoginView struct {
	ID        string         `json:"id"`
	Status    string         `json:"status"`
	Message   string         `json:"message"`
	QRData    string         `json:"qrData"`
	QRDataURL string         `json:"qrDataUrl"`
	ExpiresAt int64          `json:"expiresAt"`
	User      *accounts.User `json:"user"`
	Error     string         `json:"error"`
}

type loginSession struct {
	id        string
	status    string
	message   string
	qrKey     string
	qrData    string
	client    *http.Client
	expiresAt int64
	user      *accounts.User
	errMsg    string
	confirmed bool
}

type LoginManager struct {
	cfg      *config.Config
	store    *accounts.Store
	logger   *slog.Logger
	mu       sync.Mutex
	sessions map[string]*loginSession
}

func NewLoginManager(cfg *config.Config, store *accounts.Store, logger *slog.Logger) *LoginManager {
	if logger == nil {
		logger = slog.Default()
	}
	return &LoginManager{cfg: cfg, store: store, logger: logger, sessions: map[string]*loginSession{}}
}

func (m *LoginManager) viewLocked(s *loginSession) LoginView {
	return LoginView{
		ID: s.id, Status: s.status, Message: s.message, QRData: s.qrData,
		ExpiresAt: s.expiresAt, User: s.user, Error: s.errMsg,
	}
}

func (m *LoginManager) set(s *loginSession, fn func(*loginSession)) {
	m.mu.Lock()
	defer m.mu.Unlock()
	fn(s)
}

func (m *LoginManager) statusOf(s *loginSession) string {
	m.mu.Lock()
	defer m.mu.Unlock()
	return s.status
}

// Start creates a QR session and begins polling in the background.
func (m *LoginManager) Start(ctx context.Context) (LoginView, error) {
	qr, err := CreateQRSession(ctx, m.cfg)
	if err != nil {
		return LoginView{}, err
	}
	session := &loginSession{
		id: accounts.NewUUID(), status: "waiting", message: "等待扫码",
		qrKey: qr.QRKey, qrData: qr.QRData, client: qr.client,
		expiresAt: time.Now().Add(qrTTL).UnixMilli(),
	}
	m.mu.Lock()
	now := time.Now().UnixMilli()
	for id, existing := range m.sessions {
		if existing.expiresAt < now {
			delete(m.sessions, id)
		}
	}
	m.sessions[session.id] = session
	view := m.viewLocked(session)
	m.mu.Unlock()
	go m.loop(session)
	return view, nil
}

func (m *LoginManager) loop(s *loginSession) {
	deadline := time.UnixMilli(s.expiresAt)
	for time.Now().Before(deadline) {
		status := m.statusOf(s)
		if status == "success" || status == "cancelled" {
			return
		}
		result, err := PollQR(context.Background(), m.cfg, &QRSession{QRKey: s.qrKey, QRData: s.qrData, client: s.client})
		if err != nil {
			if time.Now().After(deadline) {
				break
			}
			m.set(s, func(x *loginSession) { x.message = err.Error() })
			time.Sleep(800 * time.Millisecond)
			continue
		}
		code := result.Status
		switch {
		case result.Token != "":
			m.set(s, func(x *loginSession) { x.status = "verifying"; x.message = "正在校验登录状态" })
			user, err := SaveToken(context.Background(), m.cfg, m.store, result.Token, "qr")
			if err != nil {
				m.set(s, func(x *loginSession) {
					x.status = "error"
					x.message = "登录校验失败：" + err.Error()
					x.errMsg = err.Error()
				})
				return
			}
			m.set(s, func(x *loginSession) { x.status = "success"; x.message = "登录成功"; x.user = user })
			m.logger.Info("login success", "uid", user.UID, "nick", user.NickName)
			return
		case code == 201:
			m.set(s, func(x *loginSession) {
				x.confirmed = true
				x.status = "scanned"
				x.message = "已扫码，请在手机上确认"
			})
		case code == 202 || code == 200:
			// waiting for the phone to confirm
		case code == 300 || code == 501:
			m.set(s, func(x *loginSession) { x.status = "expired"; x.message = "二维码已过期，请刷新" })
			return
		default:
			msg := firstNonEmpty(result.Message, "扫码失败，请刷新重试")
			m.set(s, func(x *loginSession) { x.status = "error"; x.message = msg; x.errMsg = msg })
			return
		}
		time.Sleep(500 * time.Millisecond)
	}
	if m.statusOf(s) != "success" {
		m.set(s, func(x *loginSession) {
			if x.status != "success" && x.status != "cancelled" {
				x.status = "expired"
				x.message = "二维码已过期，请刷新"
			}
		})
	}
}

func (m *LoginManager) View(id string) (LoginView, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	s, ok := m.sessions[id]
	if !ok {
		return LoginView{}, false
	}
	return m.viewLocked(s), true
}

func (m *LoginManager) Cancel(id string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if s, ok := m.sessions[id]; ok {
		s.status = "cancelled"
		s.message = "已取消登录"
	}
}

// Wait blocks until a session finishes or ctx is cancelled.
func (m *LoginManager) Wait(ctx context.Context, id string) (LoginView, error) {
	ticker := time.NewTicker(500 * time.Millisecond)
	defer ticker.Stop()
	for {
		view, ok := m.View(id)
		if !ok {
			return LoginView{}, fmt.Errorf("登录会话丢失")
		}
		switch view.Status {
		case "success", "expired", "error", "cancelled":
			return view, nil
		}
		select {
		case <-ctx.Done():
			return LoginView{}, ctx.Err()
		case <-ticker.C:
		}
	}
}

var _ = strings.TrimSpace
