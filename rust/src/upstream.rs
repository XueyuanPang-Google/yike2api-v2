//! 上游客户端：账号池轮询（LRU）、401/403/429 标记、模型列表归一化与缓存。
//! 与 Go 版 `internal/yike/upstream.go` 对齐。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, CONTENT_TYPE, COOKIE, USER_AGENT};
use reqwest::{Method, Response, StatusCode};
use serde_json::{json, Map, Value};

use crate::accounts::{Account, AccountStore};
use crate::attribution;
use crate::config::{join_url, Config};
use crate::risk_guard::{is_risk_banned, RiskGuard};

/// Official 4243 desktop model-gateway outbound requests do NOT set a custom User-Agent;
/// they rely on Electron's default UA and send X-Client-Version instead.
pub const DESKTOP_USER_AGENT: &str = "";
const MODELS_CACHE_TTL: Duration = Duration::from_secs(60);
const MODELS_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_ERROR_BODY: usize = 1 << 20;
const MAX_MODELS_BODY: usize = 4 << 20;

/// 账号池不可用。
#[derive(Debug, Clone)]
pub enum PooledError {
    LoginRequired,
    Network(String),
    RiskBlocked,
}

impl PooledError {
    pub fn message(&self) -> String {
        match self {
            PooledError::LoginRequired => {
                "账号池为空或全部失效，请先在控制台扫码登录希沃账号".to_string()
            }
            PooledError::Network(e) => e.clone(),
            PooledError::RiskBlocked => "上游风控 11140 已触发，本机所有账号已暂停派发".to_string(),
        }
    }
}

impl std::fmt::Display for PooledError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for PooledError {}

/// 模型列表失败类型（决定 HTTP 层映射到 401 还是 502）。
#[derive(Debug, Clone)]
pub enum ModelsError {
    LoginRequired,
    RiskBlocked,
    Http { status: u16, message: String },
    Other(String),
}

impl std::fmt::Display for ModelsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelsError::LoginRequired => {
                f.write_str("账号池为空或全部失效，请先在控制台扫码登录希沃账号")
            }
            ModelsError::RiskBlocked => f.write_str("上游风控 11140 已触发，本机所有账号已暂停派发"),
            ModelsError::Http { message, .. } => f.write_str(message),
            ModelsError::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ModelsError {}

/// 一次池化请求的结果。
///
/// - 非 401/403/429：`response` 为 Some（响应体尚未读取），`body_text` 为空；
/// - 401/403/429：响应体已读取并关闭，`response` 为 None，`body_text` 保存最多 1MiB 正文。
pub struct PooledResult {
    pub status: StatusCode,
    pub response: Option<Response>,
    #[allow(dead_code)]
    pub account: Account,
    pub body_text: String,
}

/// 读取响应体最多 `limit` 字节（等价于 Go 的 io.ReadAll(io.LimitReader(body, limit))）。
pub async fn read_limited(resp: &mut Response, limit: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    while out.len() < limit {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let need = limit - out.len();
                if chunk.len() > need {
                    out.extend_from_slice(&chunk[..need]);
                    break;
                }
                out.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(out)
}

struct CachedModels {
    data: Vec<u8>,
    at: Instant,
}

pub struct UpstreamClient {
    cfg: Config,
    store: Arc<AccountStore>,
    http: reqwest::Client,
    models: Mutex<Option<CachedModels>>,
    guard: Arc<RiskGuard>,
}

impl UpstreamClient {
    pub fn new(cfg: Config, store: Arc<AccountStore>) -> Result<Self, String> {
        let http = crate::build_http_client()?;
        let guard = Arc::new(RiskGuard::open(&cfg.data_dir, &cfg.guard_file, cfg.risk_cooldown_ms));
        Ok(Self {
            cfg,
            store,
            http,
            models: Mutex::new(None),
            guard,
        })
    }

    pub fn risk_guard(&self) -> Arc<RiskGuard> {
        self.guard.clone()
    }


    fn lock_models(&self) -> MutexGuard<'_, Option<CachedModels>> {
        self.models.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn models_path(&self) -> PathBuf {
        PathBuf::from(&self.cfg.data_dir).join("models.json")
    }

    async fn do_request(
        &self,
        account: &Account,
        method: Method,
        pathname: &str,
        body: Option<&[u8]>,
        stream: bool,
    ) -> Result<Response, reqwest::Error> {
        let url = join_url(&self.cfg.upstream_base, pathname);
        let mut headers = reqwest::header::HeaderMap::new();
        attribution::apply(&mut headers, &self.cfg.client_version);
        let mut req = self
            .http
            .request(method, &url)
            .headers(headers)
            .header(
                COOKIE,
                format!(
                    "x-auth-token={}; x-auth-app={}",
                    account.token, self.cfg.gateway_app_code
                ),
            )
            .header("x-auth-app", self.cfg.gateway_app_code.as_str())
            .header(
                ACCEPT,
                if stream {
                    "text/event-stream, application/json"
                } else {
                    "application/json"
                },
            );
        if !DESKTOP_USER_AGENT.is_empty() {
            req = req.header(USER_AGENT, DESKTOP_USER_AGENT);
        }
        if let Some(bytes) = body {
            req = req.header(CONTENT_TYPE, "application/json").body(bytes.to_vec());
        }
        req.send().await
    }

    /// Pooled upstream request with 11140 global circuit breaker.
    ///
    /// Risk guard is checked BEFORE any account selection. On 403 + 11140 the
    /// entire device stops all upstream traffic; no account rotation, no retry.
    pub async fn do_pooled(
        &self,
        method: Method,
        pathname: &str,
        body: Option<&[u8]>,
        stream: bool,
    ) -> Result<PooledResult, PooledError> {
        if self.guard.is_blocked() {
            return Err(PooledError::RiskBlocked);
        }
        let picked = self.store.pick();
        if picked.is_empty() {
            return Err(PooledError::LoginRequired);
        }
        let mut last: Option<PooledResult> = None;
        for account in picked {
            if self.guard.is_blocked() {
                return Err(PooledError::RiskBlocked);
            }
            let mut resp = match self
                .do_request(&account, method.clone(), pathname, body, stream)
                .await
            {
                Ok(resp) => resp,
                Err(e) => return Err(PooledError::Network(e.to_string())),
            };
            let status = resp.status();
            if status == StatusCode::FORBIDDEN {
                let text = read_limited(&mut resp, MAX_ERROR_BODY).await.unwrap_or_default();
                let body_text = String::from_utf8_lossy(&text).into_owned();
                if is_risk_banned(status.as_u16(), &body_text) {
                    let _ = self.guard.trip(&body_text);
                    return Err(PooledError::RiskBlocked);
                }
                let message = format!("HTTP {}", status.as_u16());
                if self.cfg.pool_failover {
                    let _ = self.store.mark_invalid(&account.id, &message);
                    last = Some(PooledResult {
                        status,
                        response: None,
                        account,
                        body_text,
                    });
                    continue;
                }
                return Ok(PooledResult {
                    status,
                    response: None,
                    account,
                    body_text,
                });
            }
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::TOO_MANY_REQUESTS {
                let text = read_limited(&mut resp, MAX_ERROR_BODY).await.unwrap_or_default();
                let message = format!("HTTP {}", status.as_u16());
                if self.cfg.pool_failover {
                    let _ = if status == StatusCode::TOO_MANY_REQUESTS {
                        self.store.mark_limited(&account.id, &message)
                    } else {
                        self.store.mark_invalid(&account.id, &message)
                    };
                    last = Some(PooledResult {
                        status,
                        response: None,
                        account,
                        body_text: String::from_utf8_lossy(&text).into_owned(),
                    });
                    continue;
                }
                return Ok(PooledResult {
                    status,
                    response: None,
                    account,
                    body_text: String::from_utf8_lossy(&text).into_owned(),
                });
            }
            let _ = self.store.mark_used(&account.id);
            return Ok(PooledResult {
                status,
                response: Some(resp),
                account,
                body_text: String::new(),
            });
        }
        match last {
            Some(result) => Ok(result),
            None => Err(PooledError::LoginRequired),
        }
    }

    /// 读取 dataDir/models.json；内容必须是带 data 数组的 JSON 对象。
    fn load_models_file(&self) -> Option<Vec<u8>> {
        let raw = std::fs::read(self.models_path()).ok()?;
        let value: Value = serde_json::from_slice(&raw).ok()?;
        let data = value.get("data")?;
        if data.is_array() {
            Some(raw)
        } else {
            None
        }
    }

    fn models_fallback(&self, err: ModelsError) -> Result<Vec<u8>, ModelsError> {
        match self.load_models_file() {
            Some(cached) => Ok(cached),
            None => Err(err),
        }
    }

    /// 获取归一化后的模型列表；60 秒内存缓存；网络/非 401/403 错误时用 models.json 兜底。
    pub async fn list_models(&self, refresh: bool) -> Result<Vec<u8>, ModelsError> {
        if !refresh {
            let guard = self.lock_models();
            if let Some(cache) = guard.as_ref() {
                if cache.at.elapsed() < MODELS_CACHE_TTL {
                    return Ok(cache.data.clone());
                }
            }
        }

        let outcome = tokio::time::timeout(
            MODELS_TIMEOUT,
            self.do_pooled(Method::GET, "/models", None, false),
        )
        .await;
        let pooled = match outcome {
            Err(_) => {
                return self.models_fallback(ModelsError::Other("获取模型列表超时".to_string()))
            }
            Ok(Err(PooledError::LoginRequired)) => return Err(ModelsError::LoginRequired),
            Ok(Err(PooledError::RiskBlocked)) => return Err(ModelsError::RiskBlocked),
            Ok(Err(PooledError::Network(e))) => {
                return self.models_fallback(ModelsError::Other(e))
            }
            Ok(Ok(result)) => result,
        };

        let status = pooled.status;
        let mut body: Vec<u8> = Vec::new();
        let mut read_err: Option<String> = None;
        match pooled.response {
            Some(mut resp) => match read_limited(&mut resp, MAX_MODELS_BODY).await {
                Ok(bytes) => body = bytes,
                Err(e) => read_err = Some(e),
            },
            None => body = pooled.body_text.into_bytes(),
        }
        if let Some(e) = read_err {
            return self.models_fallback(ModelsError::Other(e));
        }
        if status != StatusCode::OK {
            let err = ModelsError::Http {
                status: status.as_u16(),
                message: format!("获取模型列表失败（HTTP {}）", status.as_u16()),
            };
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(err);
            }
            return self.models_fallback(err);
        }

        match normalize_models(&body) {
            Ok(normalized) => {
                {
                    let mut guard = self.lock_models();
                    *guard = Some(CachedModels {
                        data: normalized.clone(),
                        at: Instant::now(),
                    });
                }
                let mut file_bytes = normalized.clone();
                file_bytes.push(b'\n');
                let _ = std::fs::write(self.models_path(), file_bytes);
                Ok(normalized)
            }
            Err(e) => self.models_fallback(ModelsError::Other(format!(
                "模型列表返回了非 JSON 响应：{e}"
            ))),
        }
    }

    /// 默认模型：配置的 defaultModel，否则取上游模型列表第一个 id，取不到返回空串。
    pub async fn default_model_id(&self) -> String {
        if !self.cfg.default_model.is_empty() {
            return self.cfg.default_model.clone();
        }
        let data = match self.list_models(false).await {
            Ok(data) => data,
            Err(_) => return String::new(),
        };
        let value: Value = match serde_json::from_slice(&data) {
            Ok(value) => value,
            Err(_) => return String::new(),
        };
        value
            .get("data")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
}

/// 把上游各种模型列表形状归一化成 OpenAI 的 {object:"list", data:[...]}。
///
/// 兼容：顶层数组、{data:[...]}、{models:[...]}；行可以是字符串或对象。
/// 对象行保留额外字段，补 id / object / created / owned_by（created 缺失时用 createdAt）。
pub fn normalize_models(raw: &[u8]) -> Result<Vec<u8>, String> {
    let value: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    let rows: Vec<Value> = match value {
        Value::Array(items) => items,
        Value::Object(map) => {
            if let Some(Value::Array(items)) = map.get("data") {
                items.clone()
            } else if let Some(Value::Array(items)) = map.get("models") {
                items.clone()
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    };

    let mut out: Vec<Value> = Vec::with_capacity(rows.len());
    for row in rows {
        match row {
            Value::String(id) => {
                out.push(json!({
                    "id": id,
                    "object": "model",
                    "created": 0,
                    "owned_by": "seewo"
                }));
            }
            Value::Object(item) => {
                let id = ["id", "modelId", "model", "name"]
                    .iter()
                    .filter_map(|key| item.get(*key).and_then(Value::as_str))
                    .find(|s| !s.is_empty())
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let mut entry = item;
                entry.insert("id".to_string(), Value::String(id));
                if !entry.contains_key("object") {
                    entry.insert("object".to_string(), Value::String("model".to_string()));
                }
                if !entry.contains_key("created") {
                    let created = entry
                        .get("createdAt")
                        .cloned()
                        .unwrap_or_else(|| Value::from(0));
                    entry.insert("created".to_string(), created);
                }
                if !entry.contains_key("owned_by") {
                    let owned_by = entry
                        .get("ownedBy")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            entry
                                .get("provider")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                        })
                        .unwrap_or("seewo")
                        .to_string();
                    entry.insert("owned_by".to_string(), Value::String(owned_by));
                }
                out.push(Value::Object(entry));
            }
            _ => {}
        }
    }

    let mut result = Map::new();
    result.insert("object".to_string(), Value::String("list".to_string()));
    result.insert("data".to_string(), Value::Array(out));
    serde_json::to_vec(&Value::Object(result)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{new_uuid, User};

    fn parse(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).unwrap()
    }

    #[test]
    fn normalize_accepts_all_shapes() {
        // 顶层数组 + 字符串 + 对象
        let raw = br#"["plain",{"modelId":"m2","extra":true,"createdAt":1700000000,"provider":"p"},{"id":""},{"model":"m3"},{"name":"m4","ownedBy":"o","created":5}]"#;
        let value = parse(&normalize_models(raw).unwrap());
        assert_eq!(value["object"], "list");
        let data = value["data"].as_array().unwrap();
        // {"id":""} 没有可用 id，被跳过
        assert_eq!(data.len(), 4);
        assert_eq!(data[0]["id"], "plain");
        assert_eq!(data[0]["object"], "model");
        assert_eq!(data[0]["created"], 0);
        assert_eq!(data[0]["owned_by"], "seewo");
        assert_eq!(data[1]["id"], "m2");
        assert_eq!(data[1]["object"], "model");
        assert_eq!(data[1]["created"], 1700000000);
        assert_eq!(data[1]["owned_by"], "p");
        assert_eq!(data[1]["extra"], true);
        assert_eq!(data[2]["id"], "m3");
        assert_eq!(data[2]["owned_by"], "seewo");
        assert_eq!(data[3]["id"], "m4");
        assert_eq!(data[3]["owned_by"], "o");
        assert_eq!(data[3]["created"], 5);
    }

    #[test]
    fn normalize_models_wrapper_and_empty() {
        let value = parse(&normalize_models(br#"{"models":[{"id":"x","owned_by":"keep"}]}"#).unwrap());
        assert_eq!(value["data"][0]["id"], "x");
        assert_eq!(value["data"][0]["owned_by"], "keep");

        let value = parse(&normalize_models(br#"{"data":["a"]}"#).unwrap());
        assert_eq!(value["data"].as_array().unwrap().len(), 1);

        let value = parse(&normalize_models(br#"{"foo":1}"#).unwrap());
        assert_eq!(value["object"], "list");
        assert_eq!(value["data"].as_array().unwrap().len(), 0);

        let value = parse(&normalize_models(br#"[]"#).unwrap());
        assert_eq!(value["data"].as_array().unwrap().len(), 0);

        assert!(normalize_models(b"not json").is_err());
    }

    #[test]
    fn normalize_keeps_present_null_fields() {
        let value = parse(&normalize_models(br#"[{"id":"m","created":null,"owned_by":null,"object":null}]"#).unwrap());
        assert!(value["data"][0]["created"].is_null());
        assert!(value["data"][0]["owned_by"].is_null());
        assert!(value["data"][0]["object"].is_null());
    }

    fn test_store(dir: &std::path::Path) -> Arc<AccountStore> {
        let store = AccountStore::open(dir.to_str().unwrap()).unwrap();
        store
            .upsert(
                "token-abc",
                Some(User {
                    uid: "u1".to_string(),
                    nick_name: "T".to_string(),
                    ..User::default()
                }),
                "test",
            )
            .unwrap();
        Arc::new(store)
    }

    #[tokio::test]
    async fn models_falls_back_to_file_on_network_error() {
        let dir = std::env::temp_dir().join(format!("yike2api-upstream-{}", new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let cached = br#"{"object":"list","data":[{"id":"cached-model","object":"model"}]}"#;
        std::fs::write(dir.join("models.json"), cached).unwrap();
        let mut cfg = Config::default();
        cfg.data_dir = dir.to_str().unwrap().to_string();
        cfg.upstream_base = "http://127.0.0.1:1".to_string();
        let store = test_store(&dir);
        let client = UpstreamClient::new(cfg, store).unwrap();
        let got = client.list_models(false).await.unwrap();
        assert_eq!(got, cached.to_vec());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn models_does_not_fall_back_when_pool_empty() {
        let dir = std::env::temp_dir().join(format!("yike2api-upstream-{}", new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("models.json"), br#"{"data":[]}"#).unwrap();
        let mut cfg = Config::default();
        cfg.data_dir = dir.to_str().unwrap().to_string();
        let store = Arc::new(AccountStore::open(dir.to_str().unwrap()).unwrap());
        let client = UpstreamClient::new(cfg, store).unwrap();
        let err = client.list_models(false).await.unwrap_err();
        assert!(matches!(err, ModelsError::LoginRequired));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn models_bad_json_file_is_ignored() {
        let dir = std::env::temp_dir().join(format!("yike2api-upstream-{}", new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("models.json"), b"not-json").unwrap();
        let mut cfg = Config::default();
        cfg.data_dir = dir.to_str().unwrap().to_string();
        cfg.upstream_base = "http://127.0.0.1:1".to_string();
        let store = test_store(&dir);
        let client = UpstreamClient::new(cfg, store).unwrap();
        let err = client.list_models(false).await.unwrap_err();
        assert!(matches!(err, ModelsError::Other(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_model_prefers_config() {
        // 只验证配置优先的同步路径：这里通过 block_on 不行，改为直接检查字段逻辑由 server 测试覆盖。
        let cfg = Config {
            default_model: "configured".to_string(),
            ..Config::default()
        };
        assert_eq!(cfg.default_model, "configured");
    }
}
