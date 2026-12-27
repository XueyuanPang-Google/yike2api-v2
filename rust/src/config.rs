//! 配置：环境变量（桌面 / CLI）与 JSON 覆盖（WinUI / Android / FFI）。
//!
//! 行为与 Go 版 `internal/config` 保持一致：先取默认值，再覆盖，最后归一化。

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_PORT: i32 = 8789;
pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_UPSTREAM_BASE: &str = "https://easywork-ai-server.seewo.com/agent-work-ai/v1/ai";
pub const DEFAULT_IDENTITY_ORIGIN: &str = "https://id.seewo.com";
pub const DEFAULT_SERVICE_ORIGIN: &str = "https://edu.seewo.com";
pub const DEFAULT_AUTH_APP_CODE: &str = "seewo-easywork";
pub const DEFAULT_GATEWAY_APP_CODE: &str = "EasiNote5";
pub const DEFAULT_MODERATION_RETRY: i32 = 2;

/// 拼接上游地址：去掉 base 末尾的斜杠后接 path，避免出现双斜杠。
pub fn join_url(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub data_dir: String,
    pub host: String,
    pub port: i32,
    pub api_key: String,
    /// 额外启用的本地 API Key（多 sk 管理）。与 `api_key` 任一匹配即通过。
    pub api_keys: Vec<String>,
    pub default_model: String,
    pub upstream_base: String,
    pub identity_origin: String,
    pub service_origin: String,
    pub auth_app_code: String,
    pub gateway_app_code: String,
    pub moderation_retry: i32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            data_dir: "data".to_string(),
            host: DEFAULT_HOST.to_string(),
            port: DEFAULT_PORT,
            api_key: String::new(),
            api_keys: Vec::new(),
            default_model: String::new(),
            upstream_base: DEFAULT_UPSTREAM_BASE.to_string(),
            identity_origin: DEFAULT_IDENTITY_ORIGIN.to_string(),
            service_origin: DEFAULT_SERVICE_ORIGIN.to_string(),
            auth_app_code: DEFAULT_AUTH_APP_CODE.to_string(),
            gateway_app_code: DEFAULT_GATEWAY_APP_CODE.to_string(),
            moderation_retry: DEFAULT_MODERATION_RETRY,
        }
    }
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

fn get_ci<'a>(map: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a Value> {
    // Go 的 encoding/json 先精确匹配字段名 / tag，再大小写不敏感匹配。
    if let Some(value) = map.get(key) {
        return Some(value);
    }
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn expect_string(value: &Value, field: &str) -> Result<String, String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        _ => Err(format!("配置字段 {field} 必须是字符串")),
    }
}

fn expect_i32(value: &Value, field: &str) -> Result<i32, String> {
    match value.as_i64() {
        Some(n) => i32::try_from(n).map_err(|_| format!("配置字段 {field} 超出整数范围")),
        None => Err(format!("配置字段 {field} 必须是整数")),
    }
}

impl Config {
    pub fn defaults() -> Self {
        Self::default()
    }

    /// 从环境变量构建配置，与 Go `config.FromEnv` 一致。
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Some(v) = env_non_empty("YIKE_DATA_DIR") {
            cfg.data_dir = v;
        }
        if let Some(v) = env_non_empty("HOST") {
            cfg.host = v;
        }
        if let Some(v) = env_non_empty("PORT") {
            if let Ok(n) = v.parse::<i32>() {
                if n > 0 {
                    cfg.port = n;
                }
            }
        }
        if let Some(v) = env_non_empty("YIKE_API_KEY") {
            cfg.api_key = v;
        }
        if let Some(v) = env_non_empty("YIKE_API_KEYS") {
            cfg.api_keys = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = env_non_empty("YIKE_MODEL") {
            cfg.default_model = v;
        }
        if let Some(v) = env_non_empty("YIKE_UPSTREAM") {
            cfg.upstream_base = v;
        }
        if let Some(v) = env_non_empty("YIKE_MODERATION_RETRY") {
            if let Ok(n) = v.parse::<i32>() {
                cfg.moderation_retry = n;
            }
        }
        cfg.normalize()
    }

    /// 解析 JSON 配置（camelCase）。空字符串 / null / 缺失字段保留默认值，
    /// 与 Go `config.FromJSON`（在默认值上 overlay）一致。
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let mut cfg = Self::default();
        if raw.trim().is_empty() {
            return Ok(cfg.normalize());
        }
        let value: Value = serde_json::from_str(raw).map_err(|e| format!("配置不是合法 JSON：{e}"))?;
        let map = match value {
            Value::Null => return Ok(cfg.normalize()),
            Value::Object(map) => map,
            _ => return Err("配置必须是 JSON 对象".to_string()),
        };
        if let Some(v) = get_ci(&map, "dataDir") {
            if !v.is_null() {
                cfg.data_dir = expect_string(v, "dataDir")?;
            }
        }
        if let Some(v) = get_ci(&map, "host") {
            if !v.is_null() {
                cfg.host = expect_string(v, "host")?;
            }
        }
        if let Some(v) = get_ci(&map, "port") {
            if !v.is_null() {
                cfg.port = expect_i32(v, "port")?;
            }
        }
        if let Some(v) = get_ci(&map, "apiKey") {
            if !v.is_null() {
                cfg.api_key = expect_string(v, "apiKey")?;
            }
        }
        if let Some(v) = get_ci(&map, "apiKeys") {
            if !v.is_null() {
                let items = v
                    .as_array()
                    .ok_or_else(|| "配置字段 apiKeys 必须是字符串数组".to_string())?;
                let mut keys = Vec::new();
                for item in items {
                    match item {
                        Value::String(s) => {
                            let trimmed = s.trim();
                            if !trimmed.is_empty() {
                                keys.push(trimmed.to_string());
                            }
                        }
                        Value::Null => {}
                        _ => return Err("配置字段 apiKeys 必须是字符串数组".to_string()),
                    }
                }
                cfg.api_keys = keys;
            }
        }
        if let Some(v) = get_ci(&map, "defaultModel") {
            if !v.is_null() {
                cfg.default_model = expect_string(v, "defaultModel")?;
            }
        }
        if let Some(v) = get_ci(&map, "upstreamBase") {
            if !v.is_null() {
                cfg.upstream_base = expect_string(v, "upstreamBase")?;
            }
        }
        if let Some(v) = get_ci(&map, "identityOrigin") {
            if !v.is_null() {
                cfg.identity_origin = expect_string(v, "identityOrigin")?;
            }
        }
        if let Some(v) = get_ci(&map, "serviceOrigin") {
            if !v.is_null() {
                cfg.service_origin = expect_string(v, "serviceOrigin")?;
            }
        }
        if let Some(v) = get_ci(&map, "authAppCode") {
            if !v.is_null() {
                cfg.auth_app_code = expect_string(v, "authAppCode")?;
            }
        }
        if let Some(v) = get_ci(&map, "gatewayAppCode") {
            if !v.is_null() {
                cfg.gateway_app_code = expect_string(v, "gatewayAppCode")?;
            }
        }
        if let Some(v) = get_ci(&map, "moderationRetry") {
            if !v.is_null() {
                cfg.moderation_retry = expect_i32(v, "moderationRetry")?;
            }
        }
        Ok(cfg.normalize())
    }

    /// 空值回填默认值、端口兜底、审核重试次数限制在 0..=3。
    pub fn normalize(mut self) -> Self {
        self.api_key = self.api_key.trim().to_string();
        self.api_keys = self
            .api_keys
            .into_iter()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .collect();
        if self.data_dir.is_empty() {
            self.data_dir = "data".to_string();
        }
        if self.host.is_empty() {
            self.host = DEFAULT_HOST.to_string();
        }
        if self.port <= 0 {
            self.port = DEFAULT_PORT;
        }
        if self.upstream_base.is_empty() {
            self.upstream_base = DEFAULT_UPSTREAM_BASE.to_string();
        }
        if self.identity_origin.is_empty() {
            self.identity_origin = DEFAULT_IDENTITY_ORIGIN.to_string();
        }
        if self.service_origin.is_empty() {
            self.service_origin = DEFAULT_SERVICE_ORIGIN.to_string();
        }
        if self.auth_app_code.is_empty() {
            self.auth_app_code = DEFAULT_AUTH_APP_CODE.to_string();
        }
        if self.gateway_app_code.is_empty() {
            self.gateway_app_code = DEFAULT_GATEWAY_APP_CODE.to_string();
        }
        if self.moderation_retry < 0 {
            self.moderation_retry = 0;
        }
        if self.moderation_retry > 3 {
            self.moderation_retry = 3;
        }
        self
    }

    /// 监听地址（host:port），IPv6 字面量自动加方括号。
    pub fn addr(&self) -> String {
        let host = self.host.as_str();
        if host.contains(':') && !host.starts_with('[') {
            format!("[{}]:{}", host, self.port)
        } else {
            format!("{}:{}", host, self.port)
        }
    }

    pub fn is_local_host(&self) -> bool {
        matches!(self.host.as_str(), "127.0.0.1" | "localhost" | "::1" | "[::1]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_go() {
        let cfg = Config::default();
        assert_eq!(cfg.port, 8789);
        assert_eq!(cfg.host, "127.0.0.1");
        assert_eq!(cfg.data_dir, "data");
        assert_eq!(cfg.upstream_base, DEFAULT_UPSTREAM_BASE);
        assert_eq!(cfg.identity_origin, "https://id.seewo.com");
        assert_eq!(cfg.service_origin, "https://edu.seewo.com");
        assert_eq!(cfg.auth_app_code, "seewo-easywork");
        assert_eq!(cfg.gateway_app_code, "EasiNote5");
        assert_eq!(cfg.moderation_retry, 2);
        assert_eq!(cfg.addr(), "127.0.0.1:8789");
        assert!(cfg.is_local_host());
        assert!(cfg.api_key.is_empty());
        assert!(cfg.api_keys.is_empty());
    }

    #[test]
    fn json_overlay_and_normalize() {
        let cfg = Config::from_json("{\"port\":9000,\"host\":\"0.0.0.0\",\"moderationRetry\":9}").unwrap();
        assert_eq!(cfg.port, 9000);
        assert_eq!(cfg.host, "0.0.0.0");
        assert_eq!(cfg.moderation_retry, 3);
        assert_eq!(cfg.data_dir, "data");
        assert!(!cfg.is_local_host());

        let cfg = Config::from_json("{\"dataDir\":\"\",\"port\":-1,\"moderationRetry\":-5}").unwrap();
        assert_eq!(cfg.data_dir, "data");
        assert_eq!(cfg.port, 8789);
        assert_eq!(cfg.moderation_retry, 0);

        let cfg = Config::from_json("{\"dataDir\":null,\"moderationRetry\":null}").unwrap();
        assert_eq!(cfg.data_dir, "data");
        assert_eq!(cfg.moderation_retry, 2);

        assert!(Config::from_json("{").is_err());
        assert!(Config::from_json("[1,2]").is_err());
        assert!(Config::from_json("{\"port\":\"abc\"}").is_err());
    }

    #[test]
    fn json_api_keys_accepts_string_array() {
        let cfg = Config::from_json(
            "{\"apiKey\":\" legacy-key \",\"apiKeys\":[\"sk-one\",\" sk-two \",\"\",null]}",
        )
        .unwrap();
        assert_eq!(cfg.api_key, "legacy-key");
        assert_eq!(cfg.api_keys, vec!["sk-one".to_string(), "sk-two".to_string()]);

        assert!(Config::from_json("{\"apiKeys\":\"sk-one\"}").is_err());
        assert!(Config::from_json("{\"apiKeys\":[123]}").is_err());
        let cfg = Config::from_json("{\"apiKeys\":null}").unwrap();
        assert!(cfg.api_keys.is_empty());
    }

    #[test]
    fn ipv6_addr() {
        let cfg = Config {
            host: "::1".to_string(),
            ..Config::default()
        };
        assert_eq!(cfg.addr(), "[::1]:8789");
        assert!(cfg.is_local_host());
    }

    #[test]
    fn join_url_handles_trailing_slash() {
        assert_eq!(join_url("https://x/v1/ai/", "/models"), "https://x/v1/ai/models");
        assert_eq!(join_url("https://x/v1/ai", "/chat/completions"), "https://x/v1/ai/chat/completions");
    }
}
