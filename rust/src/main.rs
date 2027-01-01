//! yike2api CLI：serve / login / status / models / token / logout / help。
//! 与 Go 版 `cmd/yike2api/main.go` 的命令与输出保持一致。

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use yike2api::accounts::AccountStore;
use yike2api::auth::{save_token, LoginManager};
use yike2api::config::{Config, DEFAULT_PORT};
use yike2api::upstream::UpstreamClient;

fn print_json(value: &serde_json::Value) {
    println!("{}", serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string()));
}

fn cmd_brake(cfg: &Config, args: &[String]) -> i32 {
    // 机器可读输出：AI agent 可直接解析 stdout；写操作需 --yes 确认。
    let guard = match yike2api::risk_guard::RiskGuard::open(&cfg.data_dir, &cfg.guard_file, cfg.risk_cooldown_ms) {
        g => g,
    };
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    let has_yes = args.iter().any(|a| a == "--yes");
    match sub {
        "status" => {
            print_json(&guard.state());
            0
        }
        "engage" => {
            if !has_yes {
                print_json(&serde_json::json!({ "ok": false, "error": "confirmation_required", "hint": "append --yes" }));
                return 2;
            }
            if guard.is_blocked() {
                print_json(&guard.state());
                return 0;
            }
            let reason = args.get(1).filter(|s| !s.starts_with("--")).cloned().unwrap_or_else(|| "manual brake".to_string());
            match guard.trip_manual(&reason) {
                Ok(()) => { print_json(&guard.state()); 0 }
                Err(e) => { print_json(&serde_json::json!({ "ok": false, "error": e })); 1 }
            }
        }
        "reset" => {
            if !has_yes {
                print_json(&serde_json::json!({ "ok": false, "error": "confirmation_required", "hint": "append --yes" }));
                return 2;
            }
            match guard.reset() {
                Ok(()) => { print_json(&guard.state()); 0 }
                Err(e) => { print_json(&serde_json::json!({ "ok": false, "error": e })); 1 }
            }
        }
        other => {
            print_json(&serde_json::json!({ "ok": false, "error": "unknown_subcommand", "subcommand": other, "usage": "brake status|engage [reason] --yes|reset --yes" }));
            2
        }
    }
}

fn cmd_readonly(cfg: &Config, command: &str, args: &[String]) -> i32 {
    let guard = yike2api::risk_guard::RiskGuard::open(&cfg.data_dir, &cfg.guard_file, cfg.risk_cooldown_ms);
    let store = match AccountStore::open(&cfg.data_dir) {
        Ok(s) => s,
        Err(e) => { print_json(&serde_json::json!({ "ok": false, "error": e })); return 1; }
    };
    match command {
        "version" => {
            print_json(&serde_json::json!({ "name": "yike2api-v2", "version": yike2api::VERSION, "core": "rust" }));
            0
        }
        "doctor" => {
            let bind_safe = cfg.ensure_bind_safe().is_ok();
            let guard_state = guard.state();
            print_json(&serde_json::json!({
                "ok": bind_safe,
                "bindSafe": bind_safe,
                "dataDir": cfg.data_dir,
                "guardFile": if cfg.guard_file.is_empty() { format!("{}/risk-guard.json", cfg.data_dir) } else { cfg.guard_file.clone() },
                "blocked": guard_state["blocked"],
                "adminTokenConfigured": !cfg.admin_token.is_empty(),
                "apiKeyConfigured": !cfg.api_key.is_empty() || !cfg.api_keys.is_empty(),
                "accountCount": store.list().len(),
                "clientVersion": cfg.client_version,
                "moderationRetry": cfg.moderation_retry,
                "poolFailover": cfg.pool_failover,
                "riskCooldownMs": cfg.risk_cooldown_ms,
            }));
            if bind_safe { 0 } else { 2 }
        }
        "config" => {
            let sub = args.first().map(|s| s.as_str()).unwrap_or("show");
            match sub {
                "show" => {
                    print_json(&serde_json::json!({
                        "dataDir": cfg.data_dir, "host": cfg.host, "port": cfg.port,
                        "apiKeyConfigured": !cfg.api_key.is_empty(), "apiKeyCount": cfg.api_keys.len(),
                        "adminTokenConfigured": !cfg.admin_token.is_empty(), "guardFile": cfg.guard_file,
                        "defaultModel": cfg.default_model, "upstreamBase": cfg.upstream_base,
                        "identityOrigin": cfg.identity_origin, "serviceOrigin": cfg.service_origin,
                        "clientVersion": cfg.client_version, "moderationRetry": cfg.moderation_retry,
                        "poolFailover": cfg.pool_failover, "riskCooldownMs": cfg.risk_cooldown_ms,
                        "riskReset": cfg.risk_reset,
                    }));
                    0
                }
                "validate" => {
                    let bind_safe = cfg.ensure_bind_safe().is_ok();
                    let errs: Vec<&str> = if bind_safe { vec![] } else { vec!["non-loopback host without API key"] };
                    print_json(&serde_json::json!({ "ok": bind_safe, "errors": errs }));
                    if bind_safe { 0 } else { 2 }
                }
                other => { print_json(&serde_json::json!({ "ok": false, "error": "unknown_subcommand", "subcommand": other, "usage": "config show|validate" })); 2 }
            }
        }
        "accounts" => {
            let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
            match sub {
                "list" => { print_json(&serde_json::json!({ "accounts": store.list() })); 0 }
                "count" => { print_json(&serde_json::json!({ "count": store.list().len(), "enabled": store.count_enabled() })); 0 }
                other => { print_json(&serde_json::json!({ "ok": false, "error": "unknown_subcommand", "subcommand": other, "usage": "accounts list|count" })); 2 }
            }
        }
        "risk-status" => { print_json(&guard.state()); 0 },
        "update-status" => { print_json(&yike2api::updater::load_state(cfg)); 0 }
        "explain-code" => {
            let code = args.first().map(|s| s.as_str()).unwrap_or("");
            let desc = match code {
                "11140" => "上游风控：账号存在异常行为，已被限制使用；核心会全局熔断，禁止换号和重试".to_string(),
                "yike_risk_blocked" => "本核心已熔断/急停，所有上游请求已暂停；需手动 reset".to_string(),
                "yike_login_required" => "账号池为空或全部失效，请扫码登录".to_string(),
                "yike_token_invalid" => "上游 401/403 登录状态无效，请重新扫码登录".to_string(),
                "yike_rate_limited" => "上游 429 限流或额度不足".to_string(),
                "admin_auth_required" => "管理面凭据无效，请检查 X-Yike-Admin".to_string(),
                "invalid_api_key" => "/v1/* 本地 API Key 无效".to_string(),
                _ => "未知错误码".to_string(),
            };
            print_json(&serde_json::json!({ "code": code, "description": desc }));
            0
        }
        _ => { print_json(&serde_json::json!({ "ok": false, "error": "unknown_command", "command": command })); 2 }
    }
}
fn usage() {
    println!(
        "yike2api-v2 - 希沃一刻 OpenAI 兼容网关\n\n\
用法:\n  yike2api serve              启动网关（默认 http://127.0.0.1:{p}）\n  yike2api login              终端扫码登录希沃账号\n  yike2api status             查看登录状态\n  yike2api models             列出可用模型\n  yike2api token <token>      手动保存 token\n  yike2api logout             清除本地账号池\n\n\
环境变量:\n  YIKE_DATA_DIR=...           数据目录（默认 ./data）\n  HOST=127.0.0.1              监听地址\n  PORT={p}                     监听端口\n  YIKE_API_KEY=sk-xxx         /v1/* 的本地 Bearer 鉴权（单 Key）\n  YIKE_API_KEYS=sk-a,sk-b     多 Key 鉴权，任一匹配即通过\n  YIKE_MODEL=xxx              默认模型\n  YIKE_UPSTREAM=...           覆盖上游地址\n  YIKE_MODERATION_RETRY=0     安全拒答自动重试次数（默认 0 关闭）\n  YIKE_CLIENT_VERSION=...     客户端版本契约（默认 1.0.4.4243）\n  YIKE_POOL_FAILOVER=0        是否允许失败换号（默认关闭）\n  YIKE_GUARD_FILE=...         熔断/急停持久文件路径\n  YIKE_ADMIN_TOKEN=...        管理面凭据（X-Yike-Admin）\n  YIKE_UPDATE_CHECK_ON_START=1 启动时检查官方客户端版本\n  YIKE_UPDATE_POLL_INTERVAL_SEC=3600 后台轮询间隔（秒）\n  YIKE_UPDATE_TIMEOUT_SEC=5   更新探测超时（秒）\n",
        p = DEFAULT_PORT
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(|s| s.as_str()).unwrap_or("serve");
    let cfg = Config::from_env();
    let code = match command {
        "serve" => cmd_serve(&cfg),
        "login" => cmd_login(&cfg),
        "status" => cmd_status(&cfg),
        "models" => cmd_models(&cfg),
        "token" => match args.get(1) {
            Some(token) => cmd_token(&cfg, token),
            None => {
                eprintln!("用法: yike2api token <x-auth-token>");
                1
            }
        },
        "logout" => cmd_logout(&cfg),
        "brake" => cmd_brake(&cfg, &args[1..]),
        "version" | "doctor" | "config" | "accounts" | "risk-status" | "update-status" | "explain-code" => cmd_readonly(&cfg, command, &args[1..]),
        "help" | "--help" | "-h" => {
            usage();
            0
        }
        other => {
            eprintln!("未知命令: {other}\n");
            usage();
            1
        }
    };
    std::process::exit(code);
}

fn open_store(cfg: &Config) -> Result<AccountStore, i32> {
    match AccountStore::open(&cfg.data_dir) {
        Ok(store) => Ok(store),
        Err(e) => {
            eprintln!("打开账号池失败：{e}");
            Err(1)
        }
    }
}

fn cmd_serve(cfg: &Config) -> i32 {
    if let Err(err) = cfg.ensure_bind_safe() {
        eprintln!("{err}");
        return 1;
    }
    let cfg_json = match serde_json::to_string(cfg) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("启动失败：{e}");
            return 1;
        }
    };
    if let Err(e) = yike2api::start(&cfg_json) {
        if e.starts_with("打开账号池失败") {
            eprintln!("{e}");
        } else {
            eprintln!("网关退出：{e}");
        }
        return 1;
    }
    println!();
    println!("  yike2api-v2 已启动");
    println!("  控制台 API: http://{}/", cfg.addr());
    println!("  OpenAI:     http://{}/v1", cfg.addr());
    println!("  上游:       {}", cfg.upstream_base);
    println!();

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("网关退出：创建信号运行时失败：{e}");
            yike2api::stop();
            return 1;
        }
    };
    rt.block_on(async {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            match signal(SignalKind::terminate()) {
                Ok(mut term) => {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {}
                        _ = term.recv() => {}
                    }
                }
                Err(_) => {
                    let _ = tokio::signal::ctrl_c().await;
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
    });
    yike2api::stop();
    0
}

fn cmd_login(cfg: &Config) -> i32 {
    let store = match open_store(cfg) {
        Ok(store) => store,
        Err(code) => return code,
    };
    let mgr = match LoginManager::new(cfg.clone(), Arc::new(store)) {
        Ok(mgr) => Arc::new(mgr),
        Err(e) => {
            eprintln!("获取登录二维码失败：{e}");
            return 1;
        }
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("获取登录二维码失败：{e}");
            return 1;
        }
    };
    rt.block_on(async move {
        let view = match mgr.clone().start().await {
            Ok(view) => view,
            Err(e) => {
                eprintln!("获取登录二维码失败：{e}");
                return 1;
            }
        };
        println!("请用希沃 App / 微信扫码登录（二维码 3 分钟内有效）：");
        println!("{}", view.qr_data);
        println!("（二维码图片由客户端根据该链接生成）");
        let mut ctrl_c = Box::pin(tokio::signal::ctrl_c());
        let mut last = String::new();
        loop {
            let current = match mgr.view(&view.id) {
                Some(view) => view,
                None => {
                    eprintln!("登录会话丢失");
                    return 1;
                }
            };
            if current.status != last {
                last = current.status.clone();
                if !current.message.is_empty() {
                    println!("{}", current.message);
                }
            }
            match current.status.as_str() {
                "success" => {
                    let mut nick = String::new();
                    if let Some(user) = &current.user {
                        nick = if user.nick_name.is_empty() {
                            user.uid.clone()
                        } else {
                            user.nick_name.clone()
                        };
                    }
                    println!("登录成功：{nick}");
                    return 0;
                }
                "expired" | "error" | "cancelled" => {
                    if !current.message.is_empty() {
                        eprintln!("{}", current.message);
                    }
                    return 1;
                }
                _ => {}
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = &mut ctrl_c => {
                    return 1;
                }
            }
        }
    })
}

fn cmd_status(cfg: &Config) -> i32 {
    let store = match open_store(cfg) {
        Ok(store) => store,
        Err(code) => return code,
    };
    let list = store.list();
    if list.is_empty() {
        println!("账号池为空。运行 `yike2api login` 扫码登录。");
        return 2;
    }
    println!("账号池共 {} 个账号：", list.len());
    for acc in &list {
        let name = if acc.nick_name.is_empty() {
            acc.uid.clone()
        } else {
            acc.nick_name.clone()
        };
        println!(
            "  {}  UID {}  [{}]  token …{}",
            name, acc.uid, acc.status, acc.token_tail
        );
    }
    0
}

#[derive(Debug, Deserialize)]
struct ModelsFile {
    #[serde(default)]
    data: Vec<ModelRow>,
}

#[derive(Debug, Deserialize)]
struct ModelRow {
    #[serde(default)]
    id: String,
    #[serde(default)]
    owned_by: String,
}

fn cmd_models(cfg: &Config) -> i32 {
    let store = match open_store(cfg) {
        Ok(store) => store,
        Err(code) => return code,
    };
    let client = match UpstreamClient::new(cfg.clone(), Arc::new(store)) {
        Ok(client) => client,
        Err(e) => {
            eprintln!("获取模型失败：{e}");
            return 1;
        }
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("获取模型失败：{e}");
            return 1;
        }
    };
    let data = match rt.block_on(client.list_models(true)) {
        Ok(data) => data,
        Err(e) => {
            eprintln!("获取模型失败：{e}");
            return 1;
        }
    };
    let file: ModelsFile = match serde_json::from_slice(&data) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("解析模型列表失败：{e}");
            return 1;
        }
    };
    if file.data.is_empty() {
        println!("上游没有返回可用模型。");
        return 0;
    }
    println!("共 {} 个模型：", file.data.len());
    for model in &file.data {
        let owner = if model.owned_by.is_empty() {
            String::new()
        } else {
            format!("  [{}]", model.owned_by)
        };
        println!("  {}{}", model.id, owner);
    }
    0
}

fn cmd_token(cfg: &Config, token: &str) -> i32 {
    let store = match open_store(cfg) {
        Ok(store) => store,
        Err(code) => return code,
    };
    let http = match yike2api::build_http_client() {
        Ok(client) => client,
        Err(e) => {
            eprintln!("token 校验失败：{e}");
            return 1;
        }
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("token 校验失败：{e}");
            return 1;
        }
    };
    match rt.block_on(save_token(&http, cfg, &store, token, "manual")) {
        Ok(user) => {
            let name = if user.nick_name.is_empty() {
                user.uid.clone()
            } else {
                user.nick_name.clone()
            };
            println!("token 已保存，账号：{name}");
            0
        }
        Err(e) => {
            eprintln!("token 校验失败：{e}");
            1
        }
    }
}

fn cmd_logout(cfg: &Config) -> i32 {
    let store = match open_store(cfg) {
        Ok(store) => store,
        Err(code) => return code,
    };
    match store.clear() {
        Ok(()) => {
            println!("已清除本地账号池。");
            0
        }
        Err(e) => {
            eprintln!("清除账号池失败：{e}");
            1
        }
    }
}
