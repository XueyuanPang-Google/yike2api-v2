//! 希沃扫码登录：创建二维码会话、长轮询、校验 token、LoginManager 后台轮询。
//! 与 Go 版 `internal/yike/auth.go` 对齐。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{HeaderMap, ACCEPT, COOKIE, SET_COOKIE};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::accounts::{new_uuid, validate_token, AccountStore, User};
use crate::config::{join_url, Config};
use crate::first_non_empty;
use crate::upstream::read_limited;

const QR_TTL_MS: i64 = 3 * 60 * 1000;
const POLL_TIMEOUT: Duration = Duration::from_secs(75);
const CREATE_TIMEOUT: Duration = Duration::from_secs(20);
const FETCH_USER_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_JSON_BODY: usize = 1 << 20;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Go 的 url.QueryEscape：字母数字与 - _ . ~ 原样，空格变 +，其余 %XX（大写）。
fn query_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// 一个扫码会话：qrkey + 二维码文本 + 创建二维码时服务端下发的 cookie。
#[derive(Debug, Clone, Default)]
pub struct QRSession {
    pub qr_key: String,
    pub qr_data: String,
    pub cookies: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct QrPollResult {
    pub status: i64,
    pub message: String,
    pub token: String,
}

#[derive(Debug, Default, Deserialize)]
struct QrPayload {
    #[serde(default, deserialize_with = "crate::null_to_default")]
    data: String,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    qrkey: String,
}

#[derive(Debug, Default, Deserialize)]
struct PollPayload {
    #[serde(default, deserialize_with = "crate::null_to_default")]
    data: PollData,
}

#[derive(Debug, Default, Deserialize)]
struct PollData {
    #[serde(default, rename = "statusCode", deserialize_with = "crate::null_to_default")]
    status_code: i64,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    message: String,
    #[serde(default, deserialize_with = "crate::null_to_default")]
    token: String,
}

fn sanitize_cookie_part(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace() && *c != ';' && *c != ',')
        .collect()
}

/// 把 Set-Cookie 头里的 name=value 收进内存 jar（忽略 Path/HttpOnly 等属性）。
fn capture_cookies(headers: &HeaderMap, jar: &mut Vec<(String, String)>) {
    for value in headers.get_all(SET_COOKIE).iter() {
        let Ok(text) = value.to_str() else {
            continue;
        };
        let lower = text.to_ascii_lowercase();
        let first = text.split(';').next().unwrap_or("").trim();
        let Some((name, val)) = first.split_once('=') else {
            continue;
        };
        let name = sanitize_cookie_part(name);
        if name.is_empty() {
            continue;
        }
        if lower.contains("max-age=0") || lower.contains("max-age=-") {
            jar.retain(|(n, _)| n != &name);
            continue;
        }
        let val = sanitize_cookie_part(val);
        if let Some(slot) = jar.iter_mut().find(|(n, _)| n == &name) {
            slot.1 = val;
        } else {
            jar.push((name, val));
        }
    }
}

/// 构造轮询用的 Cookie 头：qrkey 在前，随后是创建二维码时保存的 cookie。
fn cookie_header(qr_key: &str, cookies: &[(String, String)]) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(cookies.len() + 1);
    parts.push(format!("qrkey={}", sanitize_cookie_part(qr_key)));
    for (name, value) in cookies {
        parts.push(format!("{name}={value}"));
    }
    parts.join("; ")
}

/// 请求登录二维码：GET {identityOrigin}/scan/qrcode?oriSys={authAppCode}&type=text。
pub async fn create_qr_session(http: &reqwest::Client, cfg: &Config) -> Result<QRSession, String> {
    let endpoint = format!(
        "{}?oriSys={}&type=text",
        join_url(&cfg.identity_origin, "/scan/qrcode"),
        query_escape(&cfg.auth_app_code)
    );
    let fut = async {
        let resp = http
            .get(&endpoint)
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| format!("获取登录二维码失败：{e}"))?;
        let status = resp.status();
        let mut jar: Vec<(String, String)> = Vec::new();
        capture_cookies(resp.headers(), &mut jar);
        let mut resp = resp;
        let body = read_limited(&mut resp, MAX_JSON_BODY).await?;
        if status != StatusCode::OK {
            return Err(format!("获取登录二维码失败（HTTP {}）", status.as_u16()));
        }
        let payload: QrPayload = serde_json::from_slice(&body)
            .map_err(|e| format!("登录二维码响应格式异常：{e}"))?;
        if payload.data.is_empty() || payload.qrkey.is_empty() {
            return Err("登录二维码响应格式异常".to_string());
        }
        Ok(QRSession {
            qr_key: payload.qrkey,
            qr_data: payload.data,
            cookies: jar,
        })
    };
    match tokio::time::timeout(CREATE_TIMEOUT, fut).await {
        Ok(result) => result,
        Err(_) => Err("获取登录二维码失败：请求超时".to_string()),
    }
}

/// 长轮询扫码状态：GET {identityOrigin}/scan/pcCheckQrcode?type=long，Cookie 带 qrkey。
/// 返回 status 为业务 statusCode（缺失时回退 HTTP 状态码）、message、token。
pub async fn poll_qr(
    http: &reqwest::Client,
    cfg: &Config,
    session: &QRSession,
) -> Result<QrPollResult, String> {
    let endpoint = format!("{}?type=long", join_url(&cfg.identity_origin, "/scan/pcCheckQrcode"));
    let cookie = cookie_header(&session.qr_key, &session.cookies);
    let fut = async {
        let mut req = http.get(&endpoint).header(ACCEPT, "application/json");
        if !cookie.is_empty() {
            req = req.header(COOKIE, cookie);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("轮询扫码状态失败：{e}"))?;
        let status = resp.status();
        let mut resp = resp;
        let body = read_limited(&mut resp, MAX_JSON_BODY).await?;
        if status.as_u16() >= 400 {
            return Err(format!("轮询扫码状态失败（HTTP {}）", status.as_u16()));
        }
        let payload: PollPayload = serde_json::from_slice(&body)
            .map_err(|e| format!("扫码状态响应格式异常：{e}"))?;
        let mut code = payload.data.status_code;
        if code == 0 {
            code = status.as_u16() as i64;
        }
        Ok(QrPollResult {
            status: code,
            message: payload.data.message,
            token: payload.data.token,
        })
    };
    match tokio::time::timeout(POLL_TIMEOUT, fut).await {
        Ok(result) => result,
        Err(_) => Err("轮询扫码状态失败：请求超时".to_string()),
    }
}

fn json_string(map: &Map<String, Value>, key: &str) -> String {
    map.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// 校验 x-auth-token 并获取希沃用户资料：GET {serviceOrigin}/api/v1/auth/users/info。
pub async fn fetch_user(
    http: &reqwest::Client,
    cfg: &Config,
    token: &str,
) -> Result<User, String> {
    let endpoint = join_url(&cfg.service_origin, "/api/v1/auth/users/info");
    let fut = async {
        let resp = http
            .get(&endpoint)
            .header(ACCEPT, "application/json")
            .header(
                COOKIE,
                format!(
                    "x-token={token}; x-auth-token={token}; x-auth-app={}",
                    cfg.auth_app_code
                ),
            )
            .header("x-auth-app", cfg.auth_app_code.as_str())
            .header("x-auth-token", token)
            .send()
            .await
            .map_err(|e| format!("校验登录状态失败：{e}"))?;
        let status = resp.status();
        let mut resp = resp;
        let body = read_limited(&mut resp, MAX_JSON_BODY).await?;
        if status != StatusCode::OK {
            return Err(format!("校验登录状态失败（HTTP {}）", status.as_u16()));
        }
        let value: Value = serde_json::from_slice(&body)
            .map_err(|e| format!("用户信息响应格式异常：{e}"))?;
        let payload: Map<String, Value> = match value {
            Value::Object(map) => map,
            Value::Null => Map::new(),
            _ => return Err("用户信息响应格式异常".to_string()),
        };
        let mut code: i64 = -1;
        if let Some(v) = payload.get("error_code").and_then(Value::as_f64) {
            code = v as i64;
        } else if let Some(v) = payload.get("errorCode").and_then(Value::as_f64) {
            code = v as i64;
        }
        if code != -1 && code != 0 {
            if code == 4001 || code == 4011 {
                return Err("登录已失效".to_string());
            }
            return Err(format!("业务错误 {code}"));
        }
        let Some(data) = payload.get("data").and_then(Value::as_object) else {
            return Err("用户信息响应格式异常".to_string());
        };
        let mut uid = json_string(data, "uid");
        if uid.is_empty() {
            if let Some(n) = data.get("uid").and_then(Value::as_f64) {
                uid = format!("{}", n as i64);
            }
        }
        if uid.is_empty() {
            return Err("用户信息响应格式异常".to_string());
        }
        let real_name = json_string(data, "realName");
        let nick_name = json_string(data, "nickName");
        let username = json_string(data, "username");
        let nick_name = first_non_empty(&[nick_name.as_str(), real_name.as_str(), username.as_str()])
            .to_string();
        Ok(User {
            uid,
            nick_name,
            real_name,
            unit_name: json_string(data, "unitName"),
            stage_name: json_string(data, "stageName"),
            subject_name: json_string(data, "subjectName"),
            photo_url: json_string(data, "photoUrl"),
        })
    };
    match tokio::time::timeout(FETCH_USER_TIMEOUT, fut).await {
        Ok(result) => result,
        Err(_) => Err("校验登录状态失败：请求超时".to_string()),
    }
}

/// 校验 token -> 获取资料 -> upsert 账号池。
pub async fn save_token(
    http: &reqwest::Client,
    cfg: &Config,
    store: &AccountStore,
    token: &str,
    source: &str,
) -> Result<User, String> {
    validate_token(token)?;
    let user = fetch_user(http, cfg, token).await?;
    store.upsert(token, Some(user.clone()), source)?;
    Ok(user)
}

/// 登录会话公开视图（字段与 Go 版 LoginView 一致）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LoginView {
    pub id: String,
    pub status: String,
    pub message: String,
    pub qr_data: String,
    pub qr_data_url: String,
    pub expires_at: i64,
    pub user: Option<User>,
    pub error: String,
}

#[derive(Debug, Clone)]
struct LoginSession {
    id: String,
    status: String,
    message: String,
    qr_key: String,
    qr_data: String,
    cookies: Vec<(String, String)>,
    expires_at: i64,
    user: Option<User>,
    err_msg: String,
    #[allow(dead_code)]
    confirmed: bool,
}

fn view_of(session: &LoginSession) -> LoginView {
    LoginView {
        id: session.id.clone(),
        status: session.status.clone(),
        message: session.message.clone(),
        qr_data: session.qr_data.clone(),
        qr_data_url: String::new(),
        expires_at: session.expires_at,
        user: session.user.clone(),
        error: session.err_msg.clone(),
    }
}

/// 登录会话管理：状态 waiting / scanned / verifying / success / expired / error / cancelled。
pub struct LoginManager {
    cfg: Config,
    store: Arc<AccountStore>,
    http: reqwest::Client,
    sessions: Mutex<HashMap<String, LoginSession>>,
}

impl LoginManager {
    pub fn new(cfg: Config, store: Arc<AccountStore>) -> Result<Self, String> {
        let http = crate::build_http_client()?;
        Ok(Self {
            cfg,
            store,
            http,
            sessions: Mutex::new(HashMap::new()),
        })
    }

    /// 共享的 HTTP 客户端（供 /api/verify、/api/token 复用）。
    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    fn lock_sessions(&self) -> MutexGuard<'_, HashMap<String, LoginSession>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update<F: FnOnce(&mut LoginSession)>(&self, id: &str, f: F) {
        let mut sessions = self.lock_sessions();
        if let Some(session) = sessions.get_mut(id) {
            f(session);
        }
    }

    fn status_of(&self, id: &str) -> String {
        let sessions = self.lock_sessions();
        sessions.get(id).map(|s| s.status.clone()).unwrap_or_default()
    }

    fn snapshot(&self, id: &str) -> Option<(String, String, Vec<(String, String)>, i64)> {
        let sessions = self.lock_sessions();
        sessions
            .get(id)
            .map(|s| (s.qr_key.clone(), s.qr_data.clone(), s.cookies.clone(), s.expires_at))
    }

    /// 创建二维码会话并启动后台轮询任务。
    pub async fn start(self: Arc<Self>) -> Result<LoginView, String> {
        let qr = create_qr_session(&self.http, &self.cfg).await?;
        let id = new_uuid();
        let session = LoginSession {
            id: id.clone(),
            status: "waiting".to_string(),
            message: "等待扫码".to_string(),
            qr_key: qr.qr_key,
            qr_data: qr.qr_data,
            cookies: qr.cookies,
            expires_at: now_ms() + QR_TTL_MS,
            user: None,
            err_msg: String::new(),
            confirmed: false,
        };
        let view = {
            let mut sessions = self.lock_sessions();
            let now = now_ms();
            sessions.retain(|_, s| s.expires_at >= now);
            let view = view_of(&session);
            sessions.insert(id.clone(), session);
            view
        };
        let this = Arc::clone(&self);
        tokio::spawn(async move {
            this.run_loop(id).await;
        });
        Ok(view)
    }

    async fn run_loop(self: Arc<Self>, id: String) {
        let Some((_, _, _, deadline_ms)) = self.snapshot(&id) else {
            return;
        };
        loop {
            if now_ms() >= deadline_ms {
                break;
            }
            let status = self.status_of(&id);
            if status == "success" || status == "cancelled" {
                return;
            }
            let Some((qr_key, qr_data, cookies, _)) = self.snapshot(&id) else {
                return;
            };
            let session = QRSession {
                qr_key,
                qr_data,
                cookies,
            };
            match poll_qr(&self.http, &self.cfg, &session).await {
                Err(e) => {
                    if now_ms() >= deadline_ms {
                        break;
                    }
                    self.update(&id, |s| s.message = e);
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    continue;
                }
                Ok(result) => {
                    if !result.token.is_empty() {
                        self.update(&id, |s| {
                            s.status = "verifying".to_string();
                            s.message = "正在校验登录状态".to_string();
                        });
                        match save_token(&self.http, &self.cfg, &self.store, &result.token, "qr").await
                        {
                            Ok(user) => {
                                self.update(&id, |s| {
                                    s.status = "success".to_string();
                                    s.message = "登录成功".to_string();
                                    s.user = Some(user);
                                });
                                return;
                            }
                            Err(e) => {
                                let message = format!("登录校验失败：{e}");
                                self.update(&id, |s| {
                                    s.status = "error".to_string();
                                    s.message = message;
                                    s.err_msg = e;
                                });
                                return;
                            }
                        }
                    }
                    let code = result.status;
                    if code == 201 {
                        self.update(&id, |s| {
                            s.confirmed = true;
                            s.status = "scanned".to_string();
                            s.message = "已扫码，请在手机上确认".to_string();
                        });
                    } else if code == 202 || code == 200 {
                        // 等待手机确认
                    } else if code == 300 || code == 501 {
                        self.update(&id, |s| {
                            s.status = "expired".to_string();
                            s.message = "二维码已过期，请刷新".to_string();
                        });
                        return;
                    } else {
                        let message = if result.message.is_empty() {
                            "扫码失败，请刷新重试".to_string()
                        } else {
                            result.message
                        };
                        self.update(&id, |s| {
                            s.status = "error".to_string();
                            s.message = message.clone();
                            s.err_msg = message;
                        });
                        return;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        if self.status_of(&id) != "success" {
            self.update(&id, |s| {
                if s.status != "success" && s.status != "cancelled" {
                    s.status = "expired".to_string();
                    s.message = "二维码已过期，请刷新".to_string();
                }
            });
        }
    }

    pub fn view(&self, id: &str) -> Option<LoginView> {
        let sessions = self.lock_sessions();
        sessions.get(id).map(view_of)
    }

    pub fn cancel(&self, id: &str) {
        self.update(id, |s| {
            s.status = "cancelled".to_string();
            s.message = "已取消登录".to_string();
        });
    }

    /// 等待会话进入终态（success / expired / error / cancelled）；会话丢失返回错误。
    pub async fn wait(&self, id: &str) -> Result<LoginView, String> {
        loop {
            let view = match self.view(id) {
                Some(view) => view,
                None => return Err("登录会话丢失".to_string()),
            };
            match view.status.as_str() {
                "success" | "expired" | "error" | "cancelled" => return Ok(view),
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn query_escape_matches_go() {
        assert_eq!(query_escape("seewo-easywork"), "seewo-easywork");
        assert_eq!(query_escape("a b"), "a+b");
        assert_eq!(query_escape("a/b?c=d&e"), "a%2Fb%3Fc%3Dd%26e");
        assert_eq!(query_escape("中文"), "%E4%B8%AD%E6%96%87");
        assert_eq!(query_escape("A_z.0-9~"), "A_z.0-9~");
    }

    #[test]
    fn cookie_capture_and_header() {
        let mut headers = HeaderMap::new();
        headers.append(SET_COOKIE, HeaderValue::from_static("a=1; Path=/; HttpOnly"));
        headers.append(SET_COOKIE, HeaderValue::from_static("b=2; Secure"));
        headers.append(SET_COOKIE, HeaderValue::from_static("a=3; Path=/"));
        let mut jar = Vec::new();
        capture_cookies(&headers, &mut jar);
        assert_eq!(jar, vec![("a".to_string(), "3".to_string()), ("b".to_string(), "2".to_string())]);
        assert_eq!(cookie_header("KEY", &jar), "qrkey=KEY; a=3; b=2");

        headers.append(SET_COOKIE, HeaderValue::from_static("a=gone; Max-Age=0"));
        capture_cookies(&headers, &mut jar);
        assert_eq!(jar, vec![("b".to_string(), "2".to_string())]);

        // 非法字符被过滤，避免构造出非法 Header
        let mut weird = Vec::new();
        weird.push(("x".to_string(), "y".to_string()));
        assert_eq!(cookie_header("a\r\nb", &weird), "qrkey=ab; x=y");
    }

    #[test]
    fn login_view_json_shape() {
        let view = LoginView {
            id: "id1".to_string(),
            status: "waiting".to_string(),
            message: "等待扫码".to_string(),
            qr_data: "https://example/qr".to_string(),
            qr_data_url: String::new(),
            expires_at: 1234567890,
            user: None,
            error: String::new(),
        };
        let value = serde_json::to_value(&view).unwrap();
        assert_eq!(value["id"], "id1");
        assert_eq!(value["status"], "waiting");
        assert_eq!(value["message"], "等待扫码");
        assert_eq!(value["qrData"], "https://example/qr");
        assert_eq!(value["qrDataUrl"], "");
        assert_eq!(value["expiresAt"], 1234567890i64);
        assert_eq!(value["user"], Value::Null);
        assert_eq!(value["error"], "");
        let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 8);
    }

    #[tokio::test]
    async fn manager_view_cancel_and_missing() {
        let dir = std::env::temp_dir().join(format!("yike2api-auth-{}", new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(AccountStore::open(dir.to_str().unwrap()).unwrap());
        let mgr = LoginManager::new(Config::default(), store).unwrap();
        assert!(mgr.view("missing").is_none());
        assert_eq!(mgr.wait("missing").await.unwrap_err(), "登录会话丢失");
        mgr.cancel("missing"); // 不存在时 no-op
        let _ = std::fs::remove_dir_all(&dir);
    }
}
