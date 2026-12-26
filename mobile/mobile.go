// Package mobile is the gomobile entry point used by the Android app.
package mobile

import (
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net"
	"net/http"
	"sync"
	"time"

	"github.com/XueyuanPang-Google/yike2api-v2/internal/accounts"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/config"
	"github.com/XueyuanPang-Google/yike2api-v2/internal/server"
)

type instance struct {
	http *http.Server
	srv  *server.Server
	cfg  *config.Config
}

var (
	mu      sync.Mutex
	current *instance
)

// Start launches the gateway. configJSON fields: dataDir, host, port, apiKey, upstreamBase.
func Start(configJSON string) error {
	mu.Lock()
	defer mu.Unlock()
	if current != nil {
		return nil
	}
	cfg, err := config.FromJSON(configJSON)
	if err != nil {
		return err
	}
	store, err := accounts.Open(cfg.DataDir)
	if err != nil {
		return err
	}
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	srv := server.New(cfg, store, logger)
	listener, err := net.Listen("tcp", cfg.Addr())
	if err != nil {
		return err
	}
	httpServer := &http.Server{Handler: srv.Handler()}
	go func() { _ = httpServer.Serve(listener) }()
	current = &instance{http: httpServer, srv: srv, cfg: cfg}
	return nil
}

// Stop shuts the gateway down and releases the port.
func Stop() error {
	mu.Lock()
	defer mu.Unlock()
	if current == nil {
		return nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	err := current.http.Shutdown(ctx)
	current = nil
	return err
}

// Status returns a JSON snapshot of the running gateway.
func Status() string {
	mu.Lock()
	defer mu.Unlock()
	if current == nil {
		return `{"running":false}`
	}
	payload := current.srv.Status()
	payload["running"] = true
	b, err := json.Marshal(payload)
	if err != nil {
		return `{"running":true}`
	}
	return string(b)
}
