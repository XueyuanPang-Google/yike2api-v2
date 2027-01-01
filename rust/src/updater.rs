//! 官方客户端版本轮询（只读更新元数据接口，不触模型网关）。
//! 启动查一次，之后按配置间隔轮询；结果写入 dataDir/update-state.json。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::config::Config;
use crate::risk_guard::RiskGuard;

#[derive(Debug, Clone)]
pub struct UpdateState {
    pub checked_at: String,
    pub baseline_version: String,
    pub target_version: Option<String>,
    pub has_update: bool,
    pub error: Option<String>,
}

impl UpdateState {
    pub fn to_json(&self) -> Value {
        json!({
            "checkedAt": self.checked_at,
            "baselineVersion": self.baseline_version,
            "targetVersion": self.target_version,
            "hasUpdate": self.has_update,
            "error": self.error,
        })
    }
}

pub fn state_path(cfg: &Config) -> PathBuf {
    PathBuf::from(&cfg.data_dir).join("update-state.json")
}

pub fn load_state(cfg: &Config) -> Value {
    match fs::read_to_string(state_path(cfg)) {
        Ok(raw) => serde_json::from_str::<Value>(&raw).unwrap_or_else(|_| json!({ "hasUpdate": false })),
        Err(_) => json!({ "hasUpdate": false }),
    }
}

fn save_state(cfg: &Config, state: &UpdateState) {
    if let Some(parent) = state_path(cfg).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(state_path(cfg), format!("{}\n", state.to_json()));
}

fn parse_version(v: &str) -> Vec<u64> {
    v.split('.')
        .filter_map(|p| p.parse::<u64>().ok())
        .collect()
}

fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    parse_version(a).cmp(&parse_version(b))
}

pub fn probe_url(cfg: &Config, version: &str) -> String {
    format!(
        "{}?appKey={}&appName={}&platform={}&versionCode={}",
        cfg.update_api.trim_end_matches('/'),
        cfg.update_app_key,
        cfg.update_app_name,
        cfg.update_platform,
        version,
    )
}

pub async fn check_once(
    http: &reqwest::Client,
    cfg: &Config,
    guard: &Arc<RiskGuard>,
) -> UpdateState {
    let now = chrono::Utc::now().to_rfc3339();
    let baseline = cfg.client_version.clone();
    if guard.is_blocked() {
        return UpdateState {
            checked_at: now,
            baseline_version: baseline,
            target_version: None,
            has_update: false,
            error: Some("risk guard blocked; update probe skipped".to_string()),
        };
    }
    let url = probe_url(cfg, &baseline);
    let timeout = Duration::from_secs(cfg.update_timeout_sec.max(1));
    let result = tokio::time::timeout(timeout, http.get(&url).send()).await;
    let state = match result {
        Err(_) => UpdateState {
            checked_at: now,
            baseline_version: baseline,
            target_version: None,
            has_update: false,
            error: Some("probe timeout".to_string()),
        },
        Ok(Err(e)) => UpdateState {
            checked_at: now,
            baseline_version: baseline,
            target_version: None,
            has_update: false,
            error: Some(e.to_string()),
        },
        Ok(Ok(resp)) if !resp.status().is_success() => UpdateState {
            checked_at: now,
            baseline_version: baseline,
            target_version: None,
            has_update: false,
            error: Some(format!("probe HTTP {}", resp.status().as_u16())),
        },
        Ok(Ok(resp)) => match resp.json::<Value>().await {
            Ok(data) => {
                let target = data
                    .get("targetVersionCode")
                    .or_else(|| data.get("targetVersion"))
                    .and_then(Value::as_str)
                    .map(|s| s.to_string());
                let raw_has = data.get("hasUpdate").and_then(Value::as_bool).unwrap_or(false);
                let newer = target
                    .as_deref()
                    .map(|t| compare_versions(t, &baseline) == std::cmp::Ordering::Greater)
                    .unwrap_or(false);
                UpdateState {
                    checked_at: now,
                    baseline_version: baseline,
                    target_version: target,
                    has_update: raw_has && newer,
                    error: None,
                }
            }
            Err(e) => UpdateState {
                checked_at: now,
                baseline_version: baseline,
                target_version: None,
                has_update: false,
                error: Some(e.to_string()),
            },
        },
    };
    save_state(cfg, &state);
    state
}

pub fn spawn_poller(
    http: reqwest::Client,
    cfg: Config,
    guard: Arc<RiskGuard>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    if !cfg.update_check_on_start || cfg.update_poll_interval_sec == 0 {
        return;
    }
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(cfg.update_poll_interval_sec.max(30)));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if *shutdown_rx.borrow() { break; }
            interval.tick().await;
            if *shutdown_rx.borrow() { break; }
            tokio::select! {
                _ = check_once(&http, &cfg, &guard) => {},
                _ = shutdown_rx.changed() => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert_eq!(compare_versions("1.0.4.4243", "1.0.4.4108"), std::cmp::Ordering::Greater);
        assert_eq!(compare_versions("1.0.4.4243", "1.0.4.4243"), std::cmp::Ordering::Equal);
    }

    #[test]
    fn probe_url_has_params() {
        let cfg = Config::default();
        let url = probe_url(&cfg, "1.0.4.4243");
        assert!(url.contains("appKey="));
        assert!(url.contains("versionCode=1.0.4.4243"));
    }
}
