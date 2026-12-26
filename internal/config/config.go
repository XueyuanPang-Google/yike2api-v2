package config

import (
	"encoding/json"
	"net"
	"os"
	"strconv"
	"strings"
)

const (
	DefaultPort            = 8789
	DefaultHost            = "127.0.0.1"
	DefaultUpstreamBase    = "https://easywork-ai-server.seewo.com/agent-work-ai/v1/ai"
	DefaultIdentityOrigin  = "https://id.seewo.com"
	DefaultServiceOrigin   = "https://edu.seewo.com"
	DefaultAuthAppCode     = "seewo-easywork"
	DefaultGatewayAppCode  = "EasiNote5"
	DefaultModerationRetry = 2
)

// Config is shared by the CLI host, the Windows sidecar and the Android host.
type Config struct {
	DataDir         string `json:"dataDir"`
	Host            string `json:"host"`
	Port            int    `json:"port"`
	APIKey          string `json:"apiKey"`
	DefaultModel    string `json:"defaultModel"`
	UpstreamBase    string `json:"upstreamBase"`
	IdentityOrigin  string `json:"identityOrigin"`
	ServiceOrigin   string `json:"serviceOrigin"`
	AuthAppCode     string `json:"authAppCode"`
	GatewayAppCode  string `json:"gatewayAppCode"`
	ModerationRetry int    `json:"moderationRetry"`
}

func Defaults() *Config {
	return &Config{
		DataDir:         "data",
		Host:            DefaultHost,
		Port:            DefaultPort,
		UpstreamBase:    DefaultUpstreamBase,
		IdentityOrigin:  DefaultIdentityOrigin,
		ServiceOrigin:   DefaultServiceOrigin,
		AuthAppCode:     DefaultAuthAppCode,
		GatewayAppCode:  DefaultGatewayAppCode,
		ModerationRetry: DefaultModerationRetry,
	}
}

// FromEnv builds the desktop/server configuration from environment variables.
func FromEnv() *Config {
	cfg := Defaults()
	if v := os.Getenv("YIKE_DATA_DIR"); v != "" {
		cfg.DataDir = v
	}
	if v := os.Getenv("HOST"); v != "" {
		cfg.Host = v
	}
	if v := os.Getenv("PORT"); v != "" {
		if n, err := strconv.Atoi(v); err == nil && n > 0 {
			cfg.Port = n
		}
	}
	if v := os.Getenv("YIKE_API_KEY"); v != "" {
		cfg.APIKey = v
	}
	if v := os.Getenv("YIKE_MODEL"); v != "" {
		cfg.DefaultModel = v
	}
	if v := os.Getenv("YIKE_UPSTREAM"); v != "" {
		cfg.UpstreamBase = v
	}
	if v := os.Getenv("YIKE_MODERATION_RETRY"); v != "" {
		if n, err := strconv.Atoi(v); err == nil {
			cfg.ModerationRetry = n
		}
	}
	return cfg.Normalize()
}

// FromJSON overlays a JSON object on the defaults. Used by gomobile hosts.
func FromJSON(raw string) (*Config, error) {
	cfg := Defaults()
	if strings.TrimSpace(raw) != "" {
		if err := json.Unmarshal([]byte(raw), cfg); err != nil {
			return nil, err
		}
	}
	return cfg.Normalize(), nil
}

func (c *Config) Normalize() *Config {
	if c.DataDir == "" {
		c.DataDir = "data"
	}
	if c.Host == "" {
		c.Host = DefaultHost
	}
	if c.Port <= 0 {
		c.Port = DefaultPort
	}
	if c.UpstreamBase == "" {
		c.UpstreamBase = DefaultUpstreamBase
	}
	if c.IdentityOrigin == "" {
		c.IdentityOrigin = DefaultIdentityOrigin
	}
	if c.ServiceOrigin == "" {
		c.ServiceOrigin = DefaultServiceOrigin
	}
	if c.AuthAppCode == "" {
		c.AuthAppCode = DefaultAuthAppCode
	}
	if c.GatewayAppCode == "" {
		c.GatewayAppCode = DefaultGatewayAppCode
	}
	if c.ModerationRetry < 0 {
		c.ModerationRetry = 0
	}
	if c.ModerationRetry > 3 {
		c.ModerationRetry = 3
	}
	return c
}

func (c *Config) Addr() string {
	return net.JoinHostPort(c.Host, strconv.Itoa(c.Port))
}

func (c *Config) IsLocalHost() bool {
	switch c.Host {
	case "127.0.0.1", "localhost", "::1", "[::1]":
		return true
	default:
		return false
	}
}
