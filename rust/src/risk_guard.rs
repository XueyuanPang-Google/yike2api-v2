//! Global risk guard for Seewo Yike upstream 403 / code 11140, plus manual brake.
//! Once tripped, stop ALL outbound model traffic; rotating accounts after 11140
//! has been observed to link and ban the whole pool.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

pub const RISK_CODE: u16 = 11140;
pub const DEFAULT_COOLDOWN_MS: u64 = 2 * 60 * 60 * 1000;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn is_risk_banned(status: u16, body: &str) -> bool {
    if status != 403 {
        return false;
    }
    if body.contains("11140") {
        return true;
    }
    let lower = body.to_ascii_lowercase();
    body.contains("账号存在异常行为")
        || body.contains("已被限制使用")
        || lower.contains("restricted due to unusual activity")
        || lower.contains("request illegal")
}

struct GuardInner {
    until_ms: u64,
    reason: String,
    manual: bool,
    manual_reason: String,
}

pub struct RiskGuard {
    path: PathBuf,
    cooldown_ms: u64,
    inner: Mutex<GuardInner>,
}

impl RiskGuard {
    /// `guard_file` 优先；为空时回退 `data_dir/risk-guard.json`。
    pub fn open(data_dir: &str, guard_file: &str, cooldown_ms: u64) -> Self {
        let path = if !guard_file.is_empty() {
            PathBuf::from(guard_file)
        } else {
            let dir = if data_dir.is_empty() { "data" } else { data_dir };
            PathBuf::from(dir).join("risk-guard.json")
        };
        let mut inner = GuardInner {
            until_ms: 0,
            reason: String::new(),
            manual: false,
            manual_reason: String::new(),
        };
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(value) = serde_json::from_str::<Value>(&raw) {
                inner.until_ms = value.get("until").and_then(Value::as_u64).unwrap_or(0);
                inner.reason = value
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                inner.manual = value
                    .get("manual")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                inner.manual_reason = value
                    .get("manualReason")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
            }
        }
        Self {
            path,
            cooldown_ms,
            inner: Mutex::new(inner),
        }
    }

    pub fn is_blocked(&self) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.manual || now_ms() < guard.until_ms
    }

    pub fn state(&self) -> Value {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "blocked": guard.manual || now_ms() < guard.until_ms,
            "riskBlocked": now_ms() < guard.until_ms,
            "manual": guard.manual,
            "until": guard.until_ms,
            "reason": guard.reason,
            "manualReason": guard.manual_reason,
            "code": RISK_CODE,
        })
    }

    fn persist(&self, state: &Value) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, format!("{text}\n")).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn trip(&self, detail: &str) -> Result<(), String> {
        let next_until = now_ms().saturating_add(self.cooldown_ms);
        let reason: String = detail.chars().take(500).collect();
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.until_ms = guard.until_ms.max(next_until);
            guard.reason = reason.clone();
        }
        let state = self.state();
        self.persist(&state)?;
        eprintln!("[risk-guard] 11140 detected, all upstream traffic paused: {reason}");
        Ok(())
    }

    pub fn trip_manual(&self, detail: &str) -> Result<(), String> {
        let reason: String = detail.chars().take(500).collect();
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.manual = true;
            guard.manual_reason = reason;
        }
        let state = self.state();
        self.persist(&state)
    }

    pub fn reset(&self) -> Result<(), String> {
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.until_ms = 0;
            guard.reason.clear();
            guard.manual = false;
            guard.manual_reason.clear();
        }
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

pub fn blocked_message(state: &Value) -> String {
    let manual = state.get("manual").and_then(Value::as_bool).unwrap_or(false);
    if manual {
        let reason = state
            .get("manualReason")
            .and_then(Value::as_str)
            .unwrap_or("");
        return format!("本机紧急停车已启用，所有上游请求已暂停。{reason} 请使用 yike2api brake reset --yes 或管理接口手动恢复。");
    }
    let until = state.get("until").and_then(Value::as_u64).unwrap_or(0);
    format!(
        "上游风控 11140 已触发，本机所有账号已暂停派发（至 {}）。请停止换号重试，等待解封后使用 yike2api brake reset --yes 或管理接口手动恢复。",
        chrono::DateTime::<chrono::Utc>::from_timestamp_millis(until as i64)
            .map(|dt| dt.to_rfc3339())
            .unwrap_or_else(|| until.to_string())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_11140_only_on_403() {
        assert!(is_risk_banned(403, r#"{"code":11140,"message":"账号存在异常行为"}"#));
        assert!(is_risk_banned(403, "restricted due to unusual activity"));
        assert!(!is_risk_banned(400, "11140"));
        assert!(!is_risk_banned(403, "invalid api key"));
    }
}
