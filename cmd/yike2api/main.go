// Command yike2api is the headless core used by Windows and Android hosts.
package main

import (
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"syscall"
	"time"

	"github.com/XueyuanPang-Google/yike2api-v2/internal/accounts"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/config"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/server"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/yike"
)

func usage() {
	fmt.Printf(`yike2api-v2 - 希沃一刻 OpenAI 兼容网关

用法:
  yike2api serve              启动网关（默认 http://127.0.0.1:%d）
  yike2api login              终端扫码登录希沃账号
  yike2api status             查看登录状态
  yike2api models             列出可用模型
  yike2api token <token>      手动保存 token
  yike2api logout             清除本地账号池

环境变量:
  YIKE_DATA_DIR=...           数据目录（默认 ./data）
  HOST=127.0.0.1              监听地址
  PORT=%d                     监听端口
  YIKE_API_KEY=sk-xxx         /v1/* 的本地 Bearer 鉴权
  YIKE_MODEL=xxx              默认模型
  YIKE_UPSTREAM=...           覆盖上游地址
  YIKE_MODERATION_RETRY=2     安全拒答自动重试次数（0 关闭）
`, config.DefaultPort, config.DefaultPort)
}

func newLogger() *slog.Logger {
	return slog.New(slog.NewTextHandler(os.Stderr, &slog.HandlerOptions{Level: slog.LevelInfo}))
}

func main() {
	args := os.Args[1:]
	command := "serve"
	if len(args) > 0 {
		command = args[0]
	}
	cfg := config.FromEnv()
	switch command {
	case "serve":
		os.Exit(cmdServe(cfg))
	case "login":
		os.Exit(cmdLogin(cfg))
	case "status":
		os.Exit(cmdStatus(cfg))
	case "models":
		os.Exit(cmdModels(cfg))
	case "token":
		if len(args) < 2 {
			fmt.Fprintln(os.Stderr, "用法: yike2api token <x-auth-token>")
			os.Exit(1)
		}
		os.Exit(cmdToken(cfg, args[1]))
	case "logout":
		os.Exit(cmdLogout(cfg))
	case "help", "--help", "-h":
		usage()
	default:
		fmt.Fprintf(os.Stderr, "未知命令: %s\n\n", command)
		usage()
		os.Exit(1)
	}
}

func openStore(cfg *config.Config) (*accounts.Store, error) {
	return accounts.Open(cfg.DataDir)
}

func cmdServe(cfg *config.Config) int {
	if !cfg.IsLocalHost() && cfg.APIKey == "" {
		fmt.Fprintln(os.Stderr, "拒绝启动：绑定到非本机地址时必须设置 YIKE_API_KEY，避免账号被局域网内其他人使用。")
		return 1
	}
	store, err := openStore(cfg)
	if err != nil {
		fmt.Fprintln(os.Stderr, "打开账号池失败：", err)
		return 1
	}
	logger := newLogger()
	srv := server.New(cfg, store, logger)
	httpServer := &http.Server{Addr: cfg.Addr(), Handler: srv.Handler()}
	fmt.Println()
	fmt.Println("  yike2api-v2 已启动")
	fmt.Printf("  控制台 API: http://%s/\n", cfg.Addr())
	fmt.Printf("  OpenAI:     http://%s/v1\n", cfg.Addr())
	fmt.Printf("  上游:       %s\n", cfg.UpstreamBase)
	fmt.Println()
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	go func() {
		<-ctx.Done()
		shutdownCtx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer cancel()
		_ = httpServer.Shutdown(shutdownCtx)
	}()
	if err := httpServer.ListenAndServe(); err != nil && err != http.ErrServerClosed {
		fmt.Fprintln(os.Stderr, "网关退出：", err)
		return 1
	}
	return 0
}

func cmdLogin(cfg *config.Config) int {
	store, err := openStore(cfg)
	if err != nil {
		fmt.Fprintln(os.Stderr, "打开账号池失败：", err)
		return 1
	}
	mgr := yike.NewLoginManager(cfg, store, newLogger())
	view, err := mgr.Start(context.Background())
	if err != nil {
		fmt.Fprintln(os.Stderr, "获取登录二维码失败：", err)
		return 1
	}
	fmt.Println("请用希沃 App / 微信扫码登录（二维码 3 分钟内有效）：")
	fmt.Println(view.QRData)
	fmt.Println("（二维码图片由客户端根据该链接生成）")
	last := ""
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	for {
		current, ok := mgr.View(view.ID)
		if !ok {
			fmt.Fprintln(os.Stderr, "登录会话丢失")
			return 1
		}
		if current.Status != last {
			last = current.Status
			if current.Message != "" {
				fmt.Println(current.Message)
			}
		}
		switch current.Status {
		case "success":
			nick := ""
			if current.User != nil {
				nick = current.User.NickName
				if nick == "" {
					nick = current.User.UID
				}
			}
			fmt.Println("登录成功：" + nick)
			return 0
		case "expired", "error", "cancelled":
			if current.Message != "" {
				fmt.Fprintln(os.Stderr, current.Message)
			}
			return 1
		}
		select {
		case <-ctx.Done():
			return 1
		case <-time.After(time.Second):
		}
	}
}

func cmdStatus(cfg *config.Config) int {
	store, err := openStore(cfg)
	if err != nil {
		fmt.Fprintln(os.Stderr, "打开账号池失败：", err)
		return 1
	}
	list := store.List()
	if len(list) == 0 {
		fmt.Println("账号池为空。运行 `yike2api login` 扫码登录。")
		return 2
	}
	fmt.Printf("账号池共 %d 个账号：\n", len(list))
	for _, acc := range list {
		name := acc.NickName
		if name == "" {
			name = acc.UID
		}
		fmt.Printf("  %s  UID %s  [%s]  token …%s\n", name, acc.UID, acc.Status, acc.TokenTail)
	}
	return 0
}

func cmdModels(cfg *config.Config) int {
	store, err := openStore(cfg)
	if err != nil {
		fmt.Fprintln(os.Stderr, "打开账号池失败：", err)
		return 1
	}
	client := yike.NewClient(cfg, store, newLogger())
	data, err := client.ListModels(context.Background(), true)
	if err != nil {
		fmt.Fprintln(os.Stderr, "获取模型失败：", err)
		return 1
	}
	var file struct {
		Data []struct {
			ID      string `json:"id"`
			OwnedBy string `json:"owned_by"`
		} `json:"data"`
	}
	if err := json.Unmarshal(data, &file); err != nil {
		fmt.Fprintln(os.Stderr, "解析模型列表失败：", err)
		return 1
	}
	if len(file.Data) == 0 {
		fmt.Println("上游没有返回可用模型。")
		return 0
	}
	fmt.Printf("共 %d 个模型：\n", len(file.Data))
	for _, model := range file.Data {
		owner := ""
		if model.OwnedBy != "" {
			owner = "  [" + model.OwnedBy + "]"
		}
		fmt.Printf("  %s%s\n", model.ID, owner)
	}
	return 0
}

func cmdToken(cfg *config.Config, token string) int {
	store, err := openStore(cfg)
	if err != nil {
		fmt.Fprintln(os.Stderr, "打开账号池失败：", err)
		return 1
	}
	user, err := yike.SaveToken(context.Background(), cfg, store, token, "manual")
	if err != nil {
		fmt.Fprintln(os.Stderr, "token 校验失败：", err)
		return 1
	}
	name := user.NickName
	if name == "" {
		name = user.UID
	}
	fmt.Println("token 已保存，账号：" + name)
	return 0
}

func cmdLogout(cfg *config.Config) int {
	store, err := openStore(cfg)
	if err != nil {
		fmt.Fprintln(os.Stderr, "打开账号池失败：", err)
		return 1
	}
	if err := store.Clear(); err != nil {
		fmt.Fprintln(os.Stderr, "清除账号池失败：", err)
		return 1
	}
	fmt.Println("已清除本地账号池。")
	return 0
}
