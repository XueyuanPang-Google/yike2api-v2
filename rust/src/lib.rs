//! yike2api Rust 核心库入口。
//!
//! - 对外提供 `start` / `stop` / `status`，内部自建 Tokio 运行时线程并托管 axum 服务；
//! - `ffi` 提供 C ABI（Windows DLL），`jni_bridge`（Android）提供 JNI 静态方法；
//! - 其余模块分别对应 Go 版的 config / accounts / yike(auth, upstream, sse, aggregate, moderation) / server。

pub mod accounts;
pub mod aggregate;
pub mod attribution;
pub mod risk_guard;
pub mod updater;
pub mod auth;
pub mod config;
pub mod ffi;
#[cfg(target_os = "android")]
pub mod jni_bridge;
pub mod moderation;
pub mod server;
pub mod sse;
pub mod upstream;

pub use config::Config;
pub use server::VERSION;

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::accounts::AccountStore;
use crate::server::AppState;

/// 把 JSON null 反序列化成类型的 Default（其余值正常解析）。
/// 对应 Go 里 JSON null 对非指针字段是 no-op 的行为。
pub(crate) fn null_to_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// 返回参数里第一个非空字符串。
pub(crate) fn first_non_empty<'a>(values: &[&'a str]) -> &'a str {
    for value in values {
        if !value.is_empty() {
            return value;
        }
    }
    ""
}

/// 创建共享的 reqwest 客户端（rustls，30s 连接超时）。
pub fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败：{e}"))
}

struct Running {
    /// watch::Sender 必须存活到线程 join 完成（stop 里先 send 再 join）。
    shutdown: tokio::sync::watch::Sender<bool>,
    thread: Option<std::thread::JoinHandle<()>>,
    state: Arc<AppState>,
}

fn instance() -> &'static Mutex<Option<Running>> {
    static INSTANCE: OnceLock<Mutex<Option<Running>>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(None))
}

fn lock_instance() -> MutexGuard<'static, Option<Running>> {
    instance().lock().unwrap_or_else(|e| e.into_inner())
}

/// 启动网关。config_json 字段与 `Config` 一致（camelCase，可只填部分字段）。
///
/// 内部创建独立的 Tokio 多线程运行时线程，并等待 TCP 端口绑定成功后才返回。
/// 已在运行时返回错误（重复 start 不幂等）。
pub fn start(config_json: &str) -> Result<(), String> {
    let mut guard = lock_instance();
    if let Some(existing) = guard.as_ref() {
        let alive = existing
            .thread
            .as_ref()
            .map(|handle| !handle.is_finished())
            .unwrap_or(false);
        if alive {
            return Err("网关已在运行".to_string());
        }
    }
    if guard.is_some() {
        // 清理已经自行退出的旧实例
        guard.take();
    }

    let cfg = Config::from_json(config_json)?;
    cfg.ensure_bind_safe()?;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<Arc<AppState>, String>>();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let shutdown_poll_rx = shutdown_tx.subscribe();
    let cfg_thread = cfg.clone();

    let thread = std::thread::Builder::new()
        .name("yike2api-core".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("创建 Tokio 运行时失败：{e}")));
                    return;
                }
            };
            rt.block_on(async move {
                let store = match AccountStore::open(&cfg_thread.data_dir) {
                    Ok(store) => Arc::new(store),
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("打开账号池失败：{e}")));
                        return;
                    }
                };
                let state = match AppState::new(cfg_thread.clone(), store) {
                    Ok(state) => state,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let addr = cfg_thread.addr();
                let listener = match tokio::net::TcpListener::bind(&addr).await {
                    Ok(listener) => listener,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("监听 {addr} 失败：{e}")));
                        return;
                    }
                };
                let app = server::router(state.clone());
                // 端口已经绑定成功，通知 start() 返回。
                let _ = ready_tx.send(Ok(state.clone()));
                if cfg_thread.update_check_on_start {
                    let http = crate::build_http_client().ok();
                    if let Some(http) = http {
                        let guard = state.upstream.risk_guard();
                        crate::updater::check_once(&http, &cfg_thread, &guard).await;
                        crate::updater::spawn_poller(http, cfg_thread, guard, shutdown_poll_rx);
                    }
                }

                // 收到 stop 信号后开始 graceful shutdown；最多等 3 秒，超时直接丢弃服务 future 强制关闭。
                let mut graceful_rx = shutdown_rx.clone();
                let graceful = async move {
                    let _ = graceful_rx.changed().await;
                };
                let mut force_rx = shutdown_rx;
                let force = async move {
                    let _ = force_rx.changed().await;
                    tokio::time::sleep(Duration::from_secs(3)).await;
                };
                let mut server_fut = Box::pin(async move {
                    let _ = axum::serve(
                        listener,
                        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
                    )
                        .with_graceful_shutdown(graceful)
                        .await;
                });
                tokio::select! {
                    _ = &mut server_fut => {}
                    _ = force => {}
                }
            });
            // 显式丢弃运行时：取消后台任务并释放线程资源。
            drop(rt);
        })
        .map_err(|e| format!("创建核心线程失败：{e}"))?;

    let state = match ready_rx.recv() {
        Ok(Ok(state)) => state,
        Ok(Err(e)) => {
            let _ = thread.join();
            return Err(e);
        }
        Err(_) => {
            let _ = thread.join();
            return Err("核心线程提前退出".to_string());
        }
    };
    *guard = Some(Running {
        shutdown: shutdown_tx,
        thread: Some(thread),
        state,
    });
    Ok(())
}

/// 停止网关：发送 graceful shutdown 信号并等待核心线程退出（最多约 3 秒强制收尾）。
/// 未运行时为空操作。
pub fn stop() {
    let running = { lock_instance().take() };
    if let Some(running) = running {
        let Running {
            shutdown,
            thread,
            state,
        } = running;
        let _ = shutdown.send(true);
        if let Some(handle) = thread {
            let _ = handle.join();
        }
        drop(state);
        // shutdown（Sender）在此处释放，此时线程已经退出。
    }
}

/// 运行状态 JSON。未运行时为 `{"running":false}`；运行中在 statusPayload 基础上加 `running:true`。
pub fn status() -> String {
    let guard = lock_instance();
    match guard.as_ref() {
        None => "{\"running\":false}".to_string(),
        Some(running) => {
            let mut payload = running.state.status_value(None);
            if let Value::Object(ref mut map) = payload {
                map.insert("running".to_string(), Value::Bool(true));
            }
            serde_json::to_string(&payload).unwrap_or_else(|_| "{\"running\":true}".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn start_stop_roundtrip() {
        // 全局实例只有一个，本测试串行覆盖 未运行 -> 运行 -> 停止 的全过程。
        assert_eq!(status(), "{\"running\":false}");
        stop(); // 未运行时 stop 为空操作

        // 先占一个空闲端口再释放，把端口号交给 start。
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let dir = std::env::temp_dir().join(format!("yike2api-lib-{}", accounts::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_json = serde_json::json!({
            "dataDir": dir.to_string_lossy(),
            "host": "127.0.0.1",
            "port": port,
            "moderationRetry": 2
        })
        .to_string();

        start(&cfg_json).expect("start should bind and return");
        // 重复 start 返回错误
        assert!(start(&cfg_json).is_err());

        let snapshot = status();
        assert!(snapshot.contains("\"running\":true"), "unexpected status: {snapshot}");
        assert!(snapshot.contains("\"version\":\""), "unexpected status: {snapshot}");
        assert!(snapshot.contains("\"loggedIn\":false"), "unexpected status: {snapshot}");

        // 用阻塞 TCP 请求验证 /health 可访问
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "unexpected response: {response}");
        assert!(response.contains("\"status\":\"ok\""), "unexpected response: {response}");
        assert!(!response.contains("\"running\""), "health must not contain running flag");

        stop();
        assert_eq!(status(), "{\"running\":false}");
        // 端口应已释放，可以再次绑定
        let rebound = std::net::TcpListener::bind(("127.0.0.1", port));
        assert!(rebound.is_ok(), "port should be released after stop");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
