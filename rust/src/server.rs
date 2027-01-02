//! HTTP 服务：OpenAI 兼容 /v1/* + 本地管理 /api/*。
//! 与 Go 版 `internal/server/server.go` 对齐（路由、错误文案、CORS、鉴权、审核重试、流式透传）。

use std::sync::Arc;
use std::time::Instant;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_EXPOSE_HEADERS, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use bytes::Bytes;
use futures_util::{stream, StreamExt};
use serde_json::{json, Map, Value};

use crate::accounts::AccountStore;
use crate::aggregate::{aggregate_chat, aggregate_responses};
use crate::auth::{fetch_user, save_token, LoginManager};
use crate::config::Config;
use crate::moderation::{
    append_recovery_message, is_moderation_error, is_moderation_result_chat,
    is_moderation_result_responses, moderation_retry_count, recovery_text,
};
use crate::sse::{inspect_initial_stream, InitialKind};
use crate::risk_guard::blocked_message;
use crate::upstream::{read_limited, ModelsError, PooledError, UpstreamClient};

pub const VERSION: &str = "0.2.0";

const MAX_BODY: usize = 64 * 1024 * 1024;
const TOKEN_BODY_LIMIT: usize = 64 * 1024;
const STREAM_INSPECT_LIMIT: usize = 64 * 1024;
const UPSTREAM_ERROR_BODY_LIMIT: usize = 1 << 20;

pub struct AppState {
    pub cfg: Config,
    pub store: Arc<AccountStore>,
    pub upstream: Arc<UpstreamClient>,
    pub login: Arc<LoginManager>,
    pub started: Instant,
}

impl AppState {
    pub fn new(cfg: Config, store: Arc<AccountStore>) -> Result<Arc<Self>, String> {
        let upstream = Arc::new(UpstreamClient::new(cfg.clone(), store.clone())?);
        let login = Arc::new(LoginManager::new(cfg.clone(), store.clone())?);
        Ok(Arc::new(Self {
            cfg,
            store,
            upstream,
            login,
            started: Instant::now(),
        }))
    }

    /// /health、/api/status 与 FFI Status 共用的状态快照（字段与 Go statusPayload 一致）。
    pub fn status_value(&self, host: Option<&str>) -> Value {
        let list = self.store.list();
        let account_count = list.len();
        let logged_in = !list.is_empty();
        let (user, saved_at) = match list.first() {
            Some(first) => (
                serde_json::to_value(first).unwrap_or(Value::Null),
                Value::String(first.created_at.clone()),
            ),
            None => (Value::Null, Value::Null),
        };
        let host_value = match host {
            Some(h) if !h.is_empty() => h.to_string(),
            _ => self.cfg.addr(),
        };
        let default_model = if self.cfg.default_model.is_empty() {
            Value::Null
        } else {
            Value::String(self.cfg.default_model.clone())
        };
        json!({
            "loggedIn": logged_in,
            "user": user,
            "accounts": list,
            "accountCount": account_count,
            "savedAt": saved_at,
            "apiKeyConfigured": !configured_api_keys(&self.cfg).is_empty(),
            "apiKeyCount": configured_api_keys(&self.cfg).len(),
            "baseUrl": format!("http://{}/v1", host_value),
            "defaultModel": default_model,
            "upstream": self.cfg.upstream_base,
            "uptimeSeconds": self.started.elapsed().as_secs(),
            "riskGuard": self.upstream.risk_guard().state(),
            "version": VERSION,
        })
    }
}

/// 构建完整路由（含 CORS 与 /v1/* 鉴权中间件）。
pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(handle_root))
        .route("/health", get(handle_health))
        .route("/api/status", get(handle_status))
        .route("/api/risk-guard", get(handle_risk_guard))
        .route("/api/risk-guard/reset", post(handle_risk_guard_reset))
        .route("/api/models", get(handle_models))
        .route("/api/login", post(handle_login_start))
        .route(
            "/api/login/{id}",
            get(handle_login_view).delete(handle_login_cancel),
        )
        .route("/api/accounts", get(handle_accounts))
        .route("/api/accounts/{id}", delete(handle_account_delete))
        .route("/api/logout", post(handle_logout))
        .route("/api/verify", post(handle_verify))
        .route("/api/token", post(handle_token))
        .route("/v1/models", get(handle_models))
        .route("/v1/models/{id}", get(handle_v1_model))
        .route("/v1/chat/completions", post(handle_chat_completions))
        .route("/v1/responses", post(handle_responses))
        .route("/v1/embeddings", post(handle_embeddings))
        .fallback(handle_fallback)
        .layer(middleware::from_fn_with_state(state.clone(), cors_and_auth))
        .with_state(state)
}

fn apply_cors(headers: &mut HeaderMap) {
    headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert(
        ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("authorization, content-type, x-api-key, openai-organization"),
    );
    headers.insert(
        ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
    );
    headers.insert(
        ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("x-ai-call-id, x-ai-request-id, x-request-id"),
    );
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// /v1/* 在 apiKey 非空时校验 Authorization: Bearer ... 或 x-api-key。
fn authorized(state: &AppState, req: &Request) -> bool {
    let keys = configured_api_keys(&state.cfg);
    if keys.is_empty() {
        return true;
    }
    let mut key = String::new();
    if let Some(header) = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(rest) = header.strip_prefix("Bearer ") {
            key = rest.to_string();
        }
    }
    if key.is_empty() {
        if let Some(value) = req.headers().get("x-api-key").and_then(|v| v.to_str().ok()) {
            key = value.to_string();
        }
    }
    keys.iter()
        .any(|candidate| constant_time_eq(key.as_bytes(), candidate.as_bytes()))
}

/// 收集所有启用的本地 API Key：沿用单 `apiKey`，并合并多 sk 的 `apiKeys`。
fn configured_api_keys(cfg: &Config) -> Vec<&str> {
    std::iter::once(cfg.api_key.as_str())
        .filter(|k| !k.is_empty())
        .chain(cfg.api_keys.iter().map(String::as_str).filter(|k| !k.is_empty()))
        .collect()
}

async fn cors_and_auth(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    // 与 Go 一致：OPTIONS 直接 204，不鉴权。
    if req.method() == Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        if req.uri().path().starts_with("/v1/") {
            apply_cors(res.headers_mut());
        }
        return res;
    }
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let is_v1 = path.starts_with("/v1/");
    let is_admin = path == "/health" || path == "/" || path.starts_with("/api/");
    if is_admin && !admin_authorized(&state, &req) {
        return openai_error(
            StatusCode::UNAUTHORIZED.as_u16(),
            "管理凭据无效，请检查 X-Yike-Admin 头",
            "admin_auth_required",
            "authentication_error",
        );
    }
    if is_v1 && !authorized(&state, &req) {
        let mut res = openai_error(
            StatusCode::UNAUTHORIZED.as_u16(),
            "本地 API Key 无效，请检查 Authorization 头",
            "invalid_api_key",
            "authentication_error",
        );
        apply_cors(res.headers_mut());
        return res;
    }
    let started = Instant::now();
    let mut res = next.run(req).await;
    if is_v1 {
        apply_cors(res.headers_mut());
    }
    if is_v1 {
        eprintln!(
            "[yike2api] {} {} {}ms",
            method.as_str(),
            path,
            started.elapsed().as_millis()
        );
    }
    res
}

fn json_value<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// 等价于 Go writeJSON：application/json; charset=utf-8 + cache-control: no-store + 末尾换行。
fn json_response(status: u16, value: &Value) -> Response {
    let mut body = serde_json::to_vec(value).unwrap_or_else(|_| b"null".to_vec());
    body.push(b'\n');
    raw_json_response(status, body)
}

fn raw_json_response(status: u16, body: Vec<u8>) -> Response {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut res = Response::new(Body::from(body));
    *res.status_mut() = code;
    let headers = res.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// OpenAI 风格错误：{"error":{"message","type","code"}}。
fn openai_error(status: u16, message: &str, code: &str, typ: &str) -> Response {
    json_response(
        status,
        &json!({ "error": { "message": message, "type": typ, "code": code } }),
    )
}

/// 管理接口错误：{"error":"..."}（与 Go 的管理接口一致）。
fn plain_error(status: u16, message: &str) -> Response {
    json_response(status, &json!({ "error": message }))
}

fn host_of(headers: &HeaderMap) -> String {
    headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 简易 query 解码（'+' -> 空格，%XX -> 字节），用于读取 refresh=1。
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                match (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    (Some(hi), Some(lo)) => {
                        out.push((hi << 4) | lo);
                        i += 3;
                    }
                    _ => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_get(query: Option<&str>, key: &str) -> Option<String> {
    let query = query?;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if percent_decode(raw_key) == key {
            return Some(percent_decode(raw_value));
        }
    }
    None
}

/// 上游非 2xx 错误映射，与 Go mapUpstreamError 一致。
fn map_upstream_error(status: u16, text: &str) -> (u16, String, String) {
    if crate::risk_guard::is_risk_banned(status, text) {
        return (
            403,
            "上游风控 11140 已触发，本机所有账号已暂停派发；请停止换号重试并等待解封后手动 reset".to_string(),
            "yike_risk_blocked".to_string(),
        );
    }
    let mut detail = text.trim().to_string();
    if let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(text) {
        if let Some(error_value) = parsed.get("error") {
            match error_value {
                Value::Object(err) => {
                    if let Some(msg) = err.get("message").and_then(Value::as_str) {
                        if !msg.is_empty() {
                            detail = msg.to_string();
                        }
                    }
                }
                Value::String(msg) if !msg.is_empty() => detail = msg.clone(),
                _ => {}
            }
        } else if let Some(msg) = parsed.get("message").and_then(Value::as_str) {
            if !msg.is_empty() {
                detail = msg.to_string();
            }
        }
    }
    match status {
        401 | 403 => {
            let mut msg = format!("希沃登录状态无效或已过期（HTTP {status}），请重新扫码登录。");
            if !detail.is_empty() {
                msg.push_str("上游信息：");
                msg.push_str(&detail);
            }
            (status, msg, "yike_token_invalid".to_string())
        }
        429 => (
            status,
            format!("请求过于频繁或额度不足（HTTP 429）。{detail}"),
            "yike_rate_limited".to_string(),
        ),
        _ => {
            let mut out_status = status;
            if out_status < 400 {
                out_status = 502;
            }
            let mut msg = format!("希沃模型网关返回错误（HTTP {out_status}）");
            if !detail.is_empty() {
                msg.push('：');
                msg.push_str(&detail);
            }
            (out_status, msg, "yike_upstream_error".to_string())
        }
    }
}

// ---------------------------------------------------------------------------
// 基础与管理接口
// ---------------------------------------------------------------------------

async fn handle_root(method: Method) -> Response {
    // Go 的 "/" 处理函数：只接受 GET /，其余返回 {"error":"Not Found"}。
    if method != Method::GET {
        return json_response(404, &json!({ "error": "Not Found" }));
    }
    json_response(
        200,
        &json!({
            "name": "yike2api-v2",
            "version": VERSION,
            "api": "/v1",
            "health": "/health"
        }),
    )
}

async fn handle_health(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let mut payload = state.status_value(Some(&host_of(&headers)));
    if let Value::Object(ref mut map) = payload {
        map.insert("status".to_string(), Value::String("ok".to_string()));
    }
    json_response(200, &payload)
}

async fn handle_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    json_response(200, &state.status_value(Some(&host_of(&headers))))
}

fn ip_is_loopback(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback(),
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6
                    .to_ipv4_mapped()
                    .map(|v4| v4.is_loopback())
                    .unwrap_or(false)
        }
    }
}

/// 管理面鉴权：配置了 adminToken 时必须带对令牌；未配置时只有回环来源
/// （或服务本身仅绑定回环）可访问，绑定 0.0.0.0 后局域网来源仍被拒绝。
fn admin_authorized_for(cfg: &Config, peer_loopback: bool, provided: &str) -> bool {
    if cfg.admin_token.is_empty() {
        return cfg.is_local_host() || peer_loopback;
    }
    constant_time_eq(provided.as_bytes(), cfg.admin_token.as_bytes())
}

fn admin_authorized(state: &AppState, req: &Request) -> bool {
    let peer_loopback = req
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .map(|info| ip_is_loopback(info.0.ip()))
        .unwrap_or(false);
    let provided = req
        .headers()
        .get("x-yike-admin")
        .and_then(|v| v.to_str().ok())
        .or_else(|| {
            req.headers()
                .get(AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
        })
        .unwrap_or("");
    admin_authorized_for(&state.cfg, peer_loopback, provided)
}

async fn handle_risk_guard(State(state): State<Arc<AppState>>, req: Request) -> Response {
    if !admin_authorized(&state, &req) {
        return openai_error(401, "管理凭据无效", "admin_auth_required", "authentication_error");
    }
    json_response(200, &state.upstream.risk_guard().state())
}

async fn handle_risk_guard_reset(State(state): State<Arc<AppState>>, req: Request) -> Response {
    if !admin_authorized(&state, &req) {
        return openai_error(401, "管理凭据无效", "admin_auth_required", "authentication_error");
    }
    if let Err(e) = state.upstream.risk_guard().reset() {
        return plain_error(500, &format!("清除风控熔断失败：{e}"));
    }
    json_response(200, &json!({ "ok": true }))
}

fn risk_blocked_response(state: &AppState) -> Response {
    openai_error(
        403,
        &blocked_message(&state.upstream.risk_guard().state()),
        "yike_risk_blocked",
        "api_error",
    )
}

async fn handle_models(State(state): State<Arc<AppState>>, uri: Uri) -> Response {
    let refresh = query_get(uri.query(), "refresh")
        .map(|v| v == "1")
        .unwrap_or(false);
    match state.upstream.list_models(refresh).await {
        Ok(data) => raw_json_response(200, data),
        Err(ModelsError::LoginRequired) => openai_error(
            401,
            "尚未登录，请先在控制台扫码登录希沃账号",
            "yike_login_required",
            "authentication_error",
        ),
        Err(ModelsError::RiskBlocked) => risk_blocked_response(&state),
        Err(ModelsError::Http { status, .. }) if status == 401 || status == 403 => openai_error(
            401,
            "希沃登录状态无效或已过期，请重新扫码登录",
            "yike_token_invalid",
            "authentication_error",
        ),
        Err(err) => openai_error(
            502,
            &format!("获取模型列表失败：{err}"),
            "yike_upstream_error",
            "api_error",
        ),
    }
}

async fn handle_v1_model(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    let data = match state.upstream.list_models(false).await {
        Ok(data) => data,
        Err(err) => {
            return openai_error(
                502,
                &format!("获取模型失败：{err}"),
                "yike_upstream_error",
                "api_error",
            )
        }
    };
    let value: Value = match serde_json::from_slice(&data) {
        Ok(value) => value,
        Err(_) => {
            return openai_error(502, "获取模型失败", "yike_upstream_error", "api_error")
        }
    };
    let items = value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for item in &items {
        if item.get("id").and_then(Value::as_str) == Some(id.as_str()) {
            return json_response(200, item);
        }
    }
    openai_error(
        404,
        &format!("模型 {id} 不存在"),
        "model_not_found",
        "invalid_request_error",
    )
}

async fn handle_login_start(State(state): State<Arc<AppState>>) -> Response {
    if state.upstream.risk_guard().is_blocked() {
        return risk_blocked_response(&state);
    }
    match state.login.clone().start().await {
        Ok(view) => json_response(200, &json_value(&view)),
        Err(e) => plain_error(502, &format!("创建登录二维码失败：{e}")),
    }
}

async fn handle_login_view(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.login.view(&id) {
        Some(view) => json_response(200, &json_value(&view)),
        None => plain_error(404, "登录会话不存在或已过期"),
    }
}

async fn handle_login_cancel(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    state.login.cancel(&id);
    json_response(200, &json!({ "ok": true }))
}

async fn handle_accounts(State(state): State<Arc<AppState>>) -> Response {
    json_response(200, &json!({ "accounts": state.store.list() }))
}

async fn handle_account_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    let _ = state.store.remove(&id);
    json_response(200, &json!({ "ok": true }))
}

async fn handle_logout(State(state): State<Arc<AppState>>) -> Response {
    let _ = state.store.clear();
    json_response(200, &json!({ "ok": true }))
}

async fn handle_verify(State(state): State<Arc<AppState>>) -> Response {
    let picked = state.store.pick();
    let Some(account) = picked.first() else {
        return plain_error(401, "账号池为空");
    };
    match fetch_user(state.login.http_client(), &state.cfg, &account.token).await {
        Ok(user) => {
            let _ = state
                .store
                .upsert(&account.token, Some(user.clone()), "verify");
            json_response(200, &json!({ "ok": true, "user": user }))
        }
        Err(e) => plain_error(401, &e),
    }
}

async fn handle_token(State(state): State<Arc<AppState>>, req: Request) -> Response {
    if state.upstream.risk_guard().is_blocked() {
        return risk_blocked_response(&state);
    }
    let raw = match to_bytes(req.into_body(), TOKEN_BODY_LIMIT).await {
        Ok(raw) => raw,
        Err(_) => return plain_error(400, "请求体必须是 {\"token\":\"...\"}"),
    };
    let token = match serde_json::from_slice::<Value>(&raw) {
        Ok(Value::Object(map)) => match map.get("token") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(_) => return plain_error(400, "请求体必须是 {\"token\":\"...\"}"),
        },
        Ok(Value::Null) => String::new(),
        _ => return plain_error(400, "请求体必须是 {\"token\":\"...\"}"),
    };
    let token = token.trim().to_string();
    if token.is_empty() {
        return plain_error(400, "token 不能为空");
    }
    match save_token(
        state.login.http_client(),
        &state.cfg,
        &state.store,
        &token,
        "manual",
    )
    .await
    {
        Ok(user) => json_response(200, &json!({ "ok": true, "user": user })),
        Err(e) => plain_error(401, &e),
    }
}

async fn handle_embeddings() -> Response {
    openai_error(
        404,
        "希沃模型网关不支持 embeddings",
        "not_supported",
        "invalid_request_error",
    )
}

async fn handle_fallback(method: Method, uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/v1/") {
        openai_error(
            404,
            &format!("未知接口 {} {}", method.as_str(), path),
            "not_found",
            "invalid_request_error",
        )
    } else {
        json_response(404, &json!({ "error": "Not Found" }))
    }
}

// ---------------------------------------------------------------------------
// /v1/chat/completions 与 /v1/responses
// ---------------------------------------------------------------------------

async fn handle_chat_completions(State(state): State<Arc<AppState>>, req: Request) -> Response {
    proxy(state, req, "/chat/completions", false).await
}

async fn handle_responses(State(state): State<Arc<AppState>>, req: Request) -> Response {
    proxy(state, req, "/responses", true).await
}

fn build_stream_response<S>(upstream_headers: &HeaderMap, body_stream: S) -> Response
where
    S: futures_util::Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    let content_type = upstream_headers
        .get(CONTENT_TYPE)
        .filter(|v| !v.as_bytes().is_empty())
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("text/event-stream; charset=utf-8"));
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, content_type)
        .header(CACHE_CONTROL, "no-store")
        .header("x-accel-buffering", "no");
    for name in [
        "x-ai-call-id",
        "x-ai-request-id",
        "x-request-id",
        "x-apm-traceid",
    ] {
        if let Some(value) = upstream_headers.get(name) {
            if !value.as_bytes().is_empty() {
                builder = builder.header(name, value.clone());
            }
        }
    }
    let body = Body::from_stream(body_stream);
    builder.body(body).unwrap_or_else(|_| {
        let mut res = Response::new(Body::empty());
        *res.status_mut() = StatusCode::BAD_GATEWAY;
        res
    })
}

async fn proxy(
    state: Arc<AppState>,
    req: Request,
    pathname: &'static str,
    is_responses: bool,
) -> Response {
    let raw = match to_bytes(req.into_body(), MAX_BODY).await {
        Ok(raw) => raw,
        Err(_) => {
            return openai_error(
                413,
                "请求体超过 64MB 限制",
                "invalid_json",
                "invalid_request_error",
            )
        }
    };
    if raw.is_empty() {
        return openai_error(400, "请求体不能为空", "invalid_json", "invalid_request_error");
    }
    let mut payload: Map<String, Value> = match serde_json::from_slice::<Value>(&raw) {
        Ok(Value::Object(map)) => map,
        _ => {
            return openai_error(
                400,
                "请求体不是合法 JSON",
                "invalid_json",
                "invalid_request_error",
            )
        }
    };

    let mut model = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if model.is_empty() {
        model = if !state.cfg.default_model.is_empty() {
            state.cfg.default_model.clone()
        } else {
            state.upstream.default_model_id().await
        };
        if !model.is_empty() {
            payload.insert("model".to_string(), Value::String(model.clone()));
        }
    }
    if model.is_empty() {
        return openai_error(
            400,
            "缺少 model 字段，且无法自动选择模型",
            "model_required",
            "invalid_request_error",
        );
    }

    let client_stream = payload
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // 上游只接受 stream=true；客户端是否流式由 client_stream 决定。
    payload.insert("stream".to_string(), Value::Bool(true));

    let max_retries = moderation_retry_count(state.cfg.moderation_retry);
    let mut attempts: usize = 0;
    let mut current = payload.clone();

    loop {
        let body = match serde_json::to_vec(&current) {
            Ok(body) => body,
            Err(_) => {
                return openai_error(
                    400,
                    "请求体不是合法 JSON",
                    "invalid_json",
                    "invalid_request_error",
                )
            }
        };
        let result = match state
            .upstream
            .do_pooled(Method::POST, pathname, Some(&body), true)
            .await
        {
            Ok(result) => result,
            Err(PooledError::LoginRequired) => {
                return openai_error(
                    401,
                    "账号池为空或全部失效，请先在控制台扫码登录希沃账号",
                    "yike_login_required",
                    "authentication_error",
                )
            }
            Err(PooledError::RiskBlocked) => return risk_blocked_response(&state),
            Err(PooledError::Network(e)) => {
                return openai_error(
                    502,
                    &format!("连接希沃模型网关失败：{e}"),
                    "yike_network_error",
                    "api_error",
                )
            }
        };

        if result.status != StatusCode::OK {
            let status = result.status.as_u16();
            let mut text = result.body_text.clone();
            if text.is_empty() {
                if let Some(mut resp) = result.response {
                    if let Ok(bytes) = read_limited(&mut resp, UPSTREAM_ERROR_BODY_LIMIT).await {
                        text = String::from_utf8_lossy(&bytes).into_owned();
                    }
                }
            }
            if is_moderation_error(status, &text) && attempts < max_retries {
                attempts += 1;
                current = append_recovery_message(&payload, pathname, recovery_text(attempts - 1));
                eprintln!(
                    "[yike2api] moderation retry path={} attempt={} max={}",
                    pathname, attempts, max_retries
                );
                continue;
            }
            let (out_status, message, code) = map_upstream_error(status, &text);
            let typ = if status == 401 {
                "authentication_error"
            } else {
                "api_error"
            };
            return openai_error(out_status, &message, &code, typ);
        }

        let Some(resp) = result.response else {
            return openai_error(
                502,
                "希沃模型网关调用失败：上游响应为空",
                "yike_stream_error",
                "api_error",
            );
        };

        if client_stream {
            let upstream_headers = resp.headers().clone();
            let mut stream = Box::pin(resp.bytes_stream());
            match inspect_initial_stream(&mut stream, STREAM_INSPECT_LIMIT).await {
                Err(e) => {
                    return openai_error(
                        502,
                        &format!("希沃模型网关调用失败：{e}"),
                        "yike_stream_error",
                        "api_error",
                    )
                }
                Ok(initial) => match initial.kind {
                    InitialKind::Error { message, code } => {
                        let code = if code.is_empty() {
                            "yike_stream_error".to_string()
                        } else {
                            code
                        };
                        return openai_error(
                            502,
                            &format!("希沃模型网关调用失败：{message}"),
                            &code,
                            "api_error",
                        );
                    }
                    InitialKind::Moderation if attempts < max_retries => {
                        drop(stream);
                        attempts += 1;
                        current = append_recovery_message(
                            &payload,
                            pathname,
                            recovery_text(attempts - 1),
                        );
                        eprintln!(
                            "[yike2api] moderation retry path={} attempt={} max={}",
                            pathname, attempts, max_retries
                        );
                        continue;
                    }
                    _ => {
                        // 把检查首块时已读的字节 + 剩余流原样转发。
                        let buffered = Bytes::from(initial.buffered);
                        let prefixed = stream::once(async move {
                            Ok::<Bytes, reqwest::Error>(buffered)
                        })
                        .chain(stream);
                        return build_stream_response(&upstream_headers, prefixed);
                    }
                },
            }
        }

        // 非流式：读取完整上游 SSE 后聚合。
        let aggregated = match resp.bytes().await {
            Ok(bytes) => {
                if is_responses {
                    aggregate_responses(&bytes)
                } else {
                    aggregate_chat(&bytes, &model)
                }
            }
            Err(e) => Err(crate::sse::UpstreamError::new(e.to_string(), "")),
        };
        let result = match aggregated {
            Ok(result) => result,
            Err(err) => {
                let code = if err.code.is_empty() {
                    "yike_stream_error".to_string()
                } else {
                    err.code
                };
                return openai_error(
                    502,
                    &format!("希沃模型网关调用失败：{}", err.message),
                    &code,
                    "api_error",
                );
            }
        };
        let moderation = if is_responses {
            is_moderation_result_responses(&result)
        } else {
            is_moderation_result_chat(&result)
        };
        if moderation && attempts < max_retries {
            attempts += 1;
            current = append_recovery_message(&payload, pathname, recovery_text(attempts - 1));
            eprintln!(
                "[yike2api] moderation retry path={} attempt={} max={}",
                pathname, attempts, max_retries
            );
            continue;
        }
        return json_response(200, &Value::Object(result));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::accounts::{new_uuid, User};

    const NORMAL_CHAT_SSE: &str = concat!(
        "data:{\"id\":\"chatcmpl-ok\",\"model\":\"m\",\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
        "data:{\"id\":\"chatcmpl-ok\",\"choices\":[{\"delta\":{\"content\":\"2\"}}]}\n\n",
        "data:{\"id\":\"chatcmpl-ok\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data:{\"id\":\"chatcmpl-ok\",\"choices\":[],\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":1,\"total_tokens\":2}}\n\n",
        "data:[DONE]\n\n",
    );

    const SAFETY_CHAT_SSE: &str = concat!(
        "data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
        "data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[{\"delta\":{\"content\":\"抱歉，我无法处理该请求。\"}}]}\n\n",
        "data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data:{\"id\":\"chatcmpl-safety-ABC\",\"choices\":[],\"usage\":{\"total_tokens\":0}}\n\n",
        "data:[DONE]\n\n",
    );

    fn temp_dir(tag: &str) -> String {
        let dir = std::env::temp_dir().join(format!("yike2api-server-{tag}-{}", new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().into_owned()
    }

    async fn spawn(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await;
        });
        format!("http://{addr}")
    }

    async fn spawn_gateway(cfg: Config, store: Arc<AccountStore>) -> String {
        let state = AppState::new(cfg, store).unwrap();
        spawn(router(state)).await
    }

    #[tokio::test]
    async fn admin_surface_allows_loopback_when_bound_to_lan() {
        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("lan-admin");
        cfg.host = "0.0.0.0".to_string();
        cfg.api_key = "secret".to_string();
        let store = Arc::new(AccountStore::open(&cfg.data_dir).unwrap());
        let gw = spawn_gateway(cfg.clone(), store).await;
        let client = reqwest::Client::new();

        // 绑定 0.0.0.0 后，本机回环（WinUI 的 /health 与 /api/*）仍免 admin token。
        let health = client.get(format!("{gw}/health")).send().await.unwrap();
        assert_eq!(health.status(), reqwest::StatusCode::OK);
        let status = client.get(format!("{gw}/api/status")).send().await.unwrap();
        assert_eq!(status.status(), reqwest::StatusCode::OK);
        let root = client.get(format!("{gw}/")).send().await.unwrap();
        assert_eq!(root.status(), reqwest::StatusCode::OK);

        // 非回环来源在没有 adminToken 时一律拒绝；回环来源放行。
        assert!(!admin_authorized_for(&cfg, false, ""));
        assert!(admin_authorized_for(&cfg, true, ""));

        // 配置 adminToken 后，回环来源也必须带对令牌。
        cfg.admin_token = "admin-secret".to_string();
        assert!(!admin_authorized_for(&cfg, true, ""));
        assert!(!admin_authorized_for(&cfg, true, "wrong"));
        assert!(admin_authorized_for(&cfg, true, "admin-secret"));

        let mut cfg2 = Config::default();
        cfg2.data_dir = temp_dir("admin-token");
        cfg2.admin_token = "admin-secret".to_string();
        let store2 = Arc::new(AccountStore::open(&cfg2.data_dir).unwrap());
        let gw2 = spawn_gateway(cfg2, store2).await;
        let denied = client.get(format!("{gw2}/health")).send().await.unwrap();
        assert_eq!(denied.status(), reqwest::StatusCode::UNAUTHORIZED);
        let ok = client
            .get(format!("{gw2}/health"))
            .header("X-Yike-Admin", "admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), reqwest::StatusCode::OK);
    }

    fn store_with_account(cfg: &Config) -> Arc<AccountStore> {
        let store = Arc::new(AccountStore::open(&cfg.data_dir).unwrap());
        store
            .upsert(
                "test-token",
                Some(User {
                    uid: "u1".to_string(),
                    nick_name: "Test".to_string(),
                    ..User::default()
                }),
                "test",
            )
            .unwrap();
        store
    }

    fn last_message(body: &Bytes) -> (Option<String>, Option<String>) {
        let payload: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let last = payload
            .get("messages")
            .and_then(Value::as_array)
            .and_then(|messages| messages.last())
            .cloned()
            .unwrap_or(Value::Null);
        (
            last.get("role").and_then(Value::as_str).map(|s| s.to_string()),
            last.get("content")
                .and_then(Value::as_str)
                .map(|s| s.to_string()),
        )
    }

    async fn mock_chat_400(State(calls): State<Arc<AtomicUsize>>, body: Bytes) -> Response {
        let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 {
            return (
                StatusCode::BAD_REQUEST,
                [(CONTENT_TYPE, "application/json")],
                r#"{"message":"输入未通过内容审核，请调整后重试"}"#,
            )
                .into_response();
        }
        let (role, content) = last_message(&body);
        if role.as_deref() != Some("user") || content.as_deref() != Some("") {
            return (StatusCode::INTERNAL_SERVER_ERROR, "unexpected recovery message").into_response();
        }
        let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if payload.get("stream").and_then(Value::as_bool) != Some(true) {
            return (StatusCode::INTERNAL_SERVER_ERROR, "stream must be forced to true").into_response();
        }
        (StatusCode::OK, [(CONTENT_TYPE, "text/event-stream")], NORMAL_CHAT_SSE).into_response()
    }

    async fn mock_chat_stream(State(calls): State<Arc<AtomicUsize>>, body: Bytes) -> Response {
        let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 {
            return (StatusCode::OK, [(CONTENT_TYPE, "text/event-stream")], SAFETY_CHAT_SSE).into_response();
        }
        let (role, content) = last_message(&body);
        if role.as_deref() != Some("user") || content.as_deref() != Some("") {
            return (StatusCode::INTERNAL_SERVER_ERROR, "unexpected recovery message").into_response();
        }
        (StatusCode::OK, [(CONTENT_TYPE, "text/event-stream")], NORMAL_CHAT_SSE).into_response()
    }

    async fn mock_models() -> Response {
        (
            StatusCode::OK,
            [(CONTENT_TYPE, "application/json")],
            r#"{"data":[{"id":"auto-model","object":"model","created":0,"owned_by":"seewo"}]}"#,
        )
            .into_response()
    }

    async fn mock_chat_echo_model(body: Bytes) -> Response {
        let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let model = payload
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let sse = format!(
            "data:{{\"id\":\"chatcmpl-x\",\"model\":\"{model}\",\"choices\":[{{\"delta\":{{\"content\":\"ok\"}}}}]}}\n\ndata:[DONE]\n\n"
        );
        (StatusCode::OK, [(CONTENT_TYPE, "text/event-stream")], sse).into_response()
    }

    #[test]
    fn upstream_error_mapping_matches_go() {
        let (status, msg, code) = map_upstream_error(400, r#"{"message":"输入未通过内容审核，请调整后重试"}"#);
        assert_eq!(status, 400);
        assert_eq!(msg, "希沃模型网关返回错误（HTTP 400）：输入未通过内容审核，请调整后重试");
        assert_eq!(code, "yike_upstream_error");

        let (status, msg, code) = map_upstream_error(401, r#"{"error":{"message":"expired"}}"#);
        assert_eq!(status, 401);
        assert_eq!(msg, "希沃登录状态无效或已过期（HTTP 401），请重新扫码登录。上游信息：expired");
        assert_eq!(code, "yike_token_invalid");

        let (status, msg, code) = map_upstream_error(403, "  forbidden  ");
        assert_eq!(status, 403);
        assert_eq!(msg, "希沃登录状态无效或已过期（HTTP 403），请重新扫码登录。上游信息：forbidden");
        assert_eq!(code, "yike_token_invalid");

        let (status, msg, code) = map_upstream_error(429, "");
        assert_eq!(status, 429);
        assert_eq!(msg, "请求过于频繁或额度不足（HTTP 429）。");
        assert_eq!(code, "yike_rate_limited");

        let (status, msg, code) = map_upstream_error(429, "slow down");
        assert_eq!(msg, "请求过于频繁或额度不足（HTTP 429）。slow down");

        // 非 JSON 正文保留原文
        let (status, msg, code) = map_upstream_error(500, "internal boom");
        assert_eq!(status, 500);
        assert_eq!(msg, "希沃模型网关返回错误（HTTP 500）：internal boom");
        assert_eq!(code, "yike_upstream_error");

        // <400 归为 502
        let (status, msg, _) = map_upstream_error(302, r#"{"error":"moved"}"#);
        assert_eq!(status, 502);
        assert_eq!(msg, "希沃模型网关返回错误（HTTP 502）：moved");

        // error 为字符串 / 无 error 时的 message 字段
        let (_, msg, _) = map_upstream_error(500, r#"{"error":"plain"}"#);
        assert_eq!(msg, "希沃模型网关返回错误（HTTP 500）：plain");
        let (_, msg, _) = map_upstream_error(500, r#"{"message":"top"}"#);
        assert_eq!(msg, "希沃模型网关返回错误（HTTP 500）：top");
        // 顶层非对象 JSON 不解析
        let (_, msg, _) = map_upstream_error(500, r#"["x"]"#);
        assert_eq!(msg, "希沃模型网关返回错误（HTTP 500）：[\"x\"]");
    }

    #[test]
    fn query_and_percent_decoding() {
        assert_eq!(query_get(Some("refresh=1"), "refresh").as_deref(), Some("1"));
        assert_eq!(query_get(Some("a=1&refresh=%31"), "refresh").as_deref(), Some("1"));
        assert_eq!(query_get(Some("refresh"), "refresh").as_deref(), Some(""));
        assert_eq!(query_get(Some("x=1"), "refresh"), None);
        assert_eq!(query_get(None, "refresh"), None);
        assert_eq!(percent_decode("a+b%20c%2"), "a b c%2");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn constant_time_eq_basics() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(constant_time_eq(b"", b""));
    }

    #[tokio::test]
    async fn auth_accepts_multiple_api_keys() {
        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("multi-key-auth");
        cfg.api_keys = vec!["sk-one".to_string(), "sk-two".to_string()];
        let store = Arc::new(AccountStore::open(&cfg.data_dir).unwrap());
        let gw = spawn_gateway(cfg, store).await;
        let client = reqwest::Client::new();

        let payload: Value = client
            .get(format!("{gw}/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(payload["apiKeyConfigured"], true);
        assert_eq!(payload["apiKeyCount"], 2);

        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .header("Authorization", "Bearer sk-one")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"]["code"], "not_supported");

        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .header("x-api-key", "sk-two")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);

        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .header("Authorization", "Bearer sk-three")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn proxy_retries_moderation_400() {
        let calls = Arc::new(AtomicUsize::new(0));
        let upstream = Router::new()
            .route("/chat/completions", post(mock_chat_400))
            .with_state(calls.clone());
        let upstream_url = spawn(upstream).await;

        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("retry400");
        cfg.upstream_base = upstream_url;
        cfg.moderation_retry = 2;
        let store = store_with_account(&cfg);
        let gw = spawn_gateway(cfg, store).await;

        let client = reqwest::Client::new();
        let resp = client
            .post(format!("{gw}/v1/chat/completions"))
            .json(&json!({
                "model": "m",
                "messages": [{"role": "user", "content": "hi"}],
                "stream": false
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let result: Value = resp.json().await.unwrap();
        assert_eq!(result["choices"][0]["message"]["content"], "2");
        assert_eq!(result["object"], "chat.completion");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn proxy_retries_safety_stream() {
        let calls = Arc::new(AtomicUsize::new(0));
        let upstream = Router::new()
            .route("/chat/completions", post(mock_chat_stream))
            .with_state(calls.clone());
        let upstream_url = spawn(upstream).await;

        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("retrystream");
        cfg.upstream_base = upstream_url;
        cfg.moderation_retry = 2;
        let store = store_with_account(&cfg);
        let gw = spawn_gateway(cfg, store).await;

        let client = reqwest::Client::new();
        let resp = client
            .post(format!("{gw}/v1/chat/completions"))
            .json(&json!({
                "model": "m",
                "messages": [{"role": "user", "content": "hi"}],
                "stream": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("text/event-stream")
        );
        assert_eq!(
            resp.headers()
                .get("x-accel-buffering")
                .and_then(|v| v.to_str().ok()),
            Some("no")
        );
        let text = resp.text().await.unwrap();
        assert!(!text.contains("safety"), "client must not see the rejected stream: {text}");
        assert!(text.contains(r#""content":"2""#), "client should see the normal stream: {text}");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn proxy_resolves_default_model_from_upstream_models() {
        let upstream = Router::new()
            .route("/models", get(mock_models))
            .route("/chat/completions", post(mock_chat_echo_model));
        let upstream_url = spawn(upstream).await;

        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("defaultmodel");
        cfg.upstream_base = upstream_url;
        let store = store_with_account(&cfg);
        let gw = spawn_gateway(cfg, store).await;

        let client = reqwest::Client::new();
        let resp = client
            .post(format!("{gw}/v1/chat/completions"))
            .json(&json!({
                "messages": [{"role": "user", "content": "hi"}],
                "stream": false
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let result: Value = resp.json().await.unwrap();
        assert_eq!(result["model"], "auto-model");
        assert_eq!(result["choices"][0]["message"]["content"], "ok");

        // 模型列表接口返回归一化结果
        let models: Value = client
            .get(format!("{gw}/v1/models"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(models["object"], "list");
        assert_eq!(models["data"][0]["id"], "auto-model");

        // 单个模型接口
        let one: Value = client
            .get(format!("{gw}/v1/models/auto-model"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(one["id"], "auto-model");
        let missing = client
            .get(format!("{gw}/v1/models/nope"))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);
        let missing_body: Value = missing.json().await.unwrap();
        assert_eq!(missing_body["error"]["code"], "model_not_found");
    }

    #[tokio::test]
    async fn auth_cors_and_status_payload() {
        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("auth");
        cfg.api_key = "secret".to_string();
        cfg.default_model = "configured-model".to_string();
        let store = Arc::new(AccountStore::open(&cfg.data_dir).unwrap());
        let gw = spawn_gateway(cfg, store).await;
        let client = reqwest::Client::new();

        // /health 属管理面（回环来源免 admin token），且不应给管理面开放 CORS
        let health = client.get(format!("{gw}/health")).send().await.unwrap();
        assert_eq!(health.status(), reqwest::StatusCode::OK);
        assert!(health.headers().get("access-control-allow-origin").is_none());
        let payload: Value = health.json().await.unwrap();
        assert_eq!(payload["status"], "ok");
        assert_eq!(payload["loggedIn"], false);
        assert_eq!(payload["user"], Value::Null);
        assert_eq!(payload["accounts"], json!([]));
        assert_eq!(payload["accountCount"], 0);
        assert_eq!(payload["savedAt"], Value::Null);
        assert_eq!(payload["apiKeyConfigured"], true);
        assert_eq!(payload["defaultModel"], "configured-model");
        assert_eq!(payload["version"], VERSION);
        assert_eq!(payload["baseUrl"], format!("{gw}/v1"));
        assert!(payload["uptimeSeconds"].is_u64());
        assert!(payload.get("running").is_none());
        assert_eq!(payload["riskGuard"]["blocked"], false);

        // /v1/* 无 key -> 401
        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"]["code"], "invalid_api_key");
        assert_eq!(body["error"]["type"], "authentication_error");
        assert_eq!(body["error"]["message"], "本地 API Key 无效，请检查 Authorization 头");

        // 错误的 key -> 401
        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .header("Authorization", "Bearer wrong")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);

        // x-api-key 正确 -> 到达路由（embeddings 404）
        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .header("x-api-key", "secret")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"]["code"], "not_supported");
        assert_eq!(body["error"]["message"], "希沃模型网关不支持 embeddings");

        // Bearer 正确
        let resp = client
            .post(format!("{gw}/v1/embeddings"))
            .header("Authorization", "Bearer secret")
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);

        // OPTIONS 不鉴权，204 + CORS
        let resp = client
            .request(
                reqwest::Method::OPTIONS,
                format!("{gw}/v1/chat/completions"),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
        assert_eq!(
            resp.headers()
                .get("access-control-allow-methods")
                .and_then(|v| v.to_str().ok()),
            Some("GET, POST, DELETE, OPTIONS")
        );

        // 管理接口不受 API Key 保护
        let status: Value = client
            .get(format!("{gw}/api/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status["apiKeyConfigured"], true);
        assert!(status.get("status").is_none());
    }

    #[tokio::test]
    async fn risk_guard_blocks_and_requires_admin_reset() {
        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("risk-guard");
        cfg.admin_token = "admin-secret".to_string();
        let store = Arc::new(AccountStore::open(&cfg.data_dir).unwrap());
        let gw = spawn_gateway(cfg.clone(), store).await;
        let client = reqwest::Client::new();

        let guard = client.get(format!("{gw}/api/risk-guard")).send().await.unwrap();
        assert_eq!(guard.status(), reqwest::StatusCode::UNAUTHORIZED);
        let guard = client
            .get(format!("{gw}/api/risk-guard"))
            .header("X-Yike-Admin", "admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(guard.status(), reqwest::StatusCode::OK);
        let state: Value = guard.json().await.unwrap();
        assert_eq!(state["blocked"], false);

        // 模拟 11140 命中后持久化熔断状态
        let risk = crate::risk_guard::RiskGuard::open(&cfg.data_dir, &cfg.guard_file, cfg.risk_cooldown_ms);
        risk.trip("11140").unwrap();
        assert!(risk.is_blocked());

        // 无 admin token 不能 reset
        let reset = client.post(format!("{gw}/api/risk-guard/reset")).send().await.unwrap();
        assert_eq!(reset.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 带 admin token 可以 reset
        let reset = client
            .post(format!("{gw}/api/risk-guard/reset"))
            .header("X-Yike-Admin", "admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(reset.status(), reqwest::StatusCode::OK);
        assert!(!crate::risk_guard::RiskGuard::open(&cfg.data_dir, &cfg.guard_file, cfg.risk_cooldown_ms).is_blocked());
    }

    #[tokio::test]
    async fn fallback_root_and_admin_errors() {
        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("fallback");
        let store = Arc::new(AccountStore::open(&cfg.data_dir).unwrap());
        let gw = spawn_gateway(cfg, store).await;
        let client = reqwest::Client::new();

        let root: Value = client.get(format!("{gw}/")).send().await.unwrap().json().await.unwrap();
        assert_eq!(root["name"], "yike2api-v2");
        assert_eq!(root["version"], VERSION);
        assert_eq!(root["api"], "/v1");
        assert_eq!(root["health"], "/health");

        let unknown = client.get(format!("{gw}/v1/unknown")).send().await.unwrap();
        assert_eq!(unknown.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = unknown.json().await.unwrap();
        assert_eq!(body["error"]["code"], "not_found");
        assert_eq!(body["error"]["message"], "未知接口 GET /v1/unknown");

        let other = client.get(format!("{gw}/nope")).send().await.unwrap();
        assert_eq!(other.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = other.json().await.unwrap();
        assert_eq!(body["error"], "Not Found");

        // 空账号池：/v1/models -> 401 yike_login_required（OpenAI 错误结构）
        let resp = client.get(format!("{gw}/v1/models")).send().await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"]["code"], "yike_login_required");
        assert_eq!(body["error"]["type"], "authentication_error");

        // 管理接口：登录会话不存在 -> {"error": "..."}
        let resp = client.get(format!("{gw}/api/login/missing")).send().await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "登录会话不存在或已过期");

        // token 接口参数校验
        let resp = client
            .post(format!("{gw}/api/token"))
            .body("not json")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "请求体必须是 {\"token\":\"...\"}");

        let resp = client
            .post(format!("{gw}/api/token"))
            .json(&json!({"token": "   "}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "token 不能为空");

        // /api/accounts、/api/logout、/api/verify（空池）
        let accounts: Value = client
            .get(format!("{gw}/api/accounts"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(accounts["accounts"], json!([]));

        let logout: Value = client
            .post(format!("{gw}/api/logout"))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(logout["ok"], true);

        let verify = client
            .post(format!("{gw}/api/verify"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(verify.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = verify.json().await.unwrap();
        assert_eq!(body["error"], "账号池为空");

        // 空请求体 -> invalid_json
        let resp = client
            .post(format!("{gw}/v1/chat/completions"))
            .header(CONTENT_TYPE, "application/json")
            .body("")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"]["message"], "请求体不能为空");
        assert_eq!(body["error"]["code"], "invalid_json");

        // 非对象 JSON -> invalid_json
        let resp = client
            .post(format!("{gw}/v1/chat/completions"))
            .body("[1,2,3]")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"]["message"], "请求体不是合法 JSON");
    }

    #[tokio::test]
    async fn verify_and_token_validation_errors() {
        // 有账号时 /api/verify 会去请求 serviceOrigin；这里指向不可达地址验证错误结构。
        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("verify");
        cfg.service_origin = "http://127.0.0.1:1".to_string();
        let store = store_with_account(&cfg);
        let gw = spawn_gateway(cfg, store).await;
        let client = reqwest::Client::new();

        let verify = client
            .post(format!("{gw}/api/verify"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(verify.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = verify.json().await.unwrap();
        assert!(body["error"].as_str().unwrap().starts_with("校验登录状态失败："));

        // 含非法字符的 token 在本地就被拒绝
        let resp = client
            .post(format!("{gw}/api/token"))
            .json(&json!({"token": "bad token"}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "token 格式不合法");
    }

    #[tokio::test]
    async fn status_and_accounts_reflect_store() {
        let mut cfg = Config::default();
        cfg.data_dir = temp_dir("status");
        cfg.default_model = String::new();
        let store = store_with_account(&cfg);
        let gw = spawn_gateway(cfg, store.clone()).await;
        let client = reqwest::Client::new();

        let payload: Value = client
            .get(format!("{gw}/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(payload["loggedIn"], true);
        assert_eq!(payload["accountCount"], 1);
        assert_eq!(payload["user"]["uid"], "u1");
        // "test-token" 的后 6 个字符是 "-token"
        assert_eq!(payload["user"]["tokenTail"], "-token");
        assert!(payload["user"]["lastUsedAt"].is_null());
        assert_eq!(payload["savedAt"], payload["user"]["createdAt"]);
        assert_eq!(payload["defaultModel"], Value::Null);

        // 删除账号
        let id = payload["user"]["id"].as_str().unwrap().to_string();
        let resp: Value = client
            .delete(format!("{gw}/api/accounts/{id}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(resp["ok"], true);
        assert_eq!(store.list().len(), 0);
    }
}
