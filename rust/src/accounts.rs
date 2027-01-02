//! 账号池：dataDir/accounts.json（与 Go / Node 版兼容），首次为空时迁移 auth.json。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

/// Go 版时间格式：2006-01-02T15:04:05.000Z（UTC，毫秒）。
pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// 随机 v4 UUID。
pub fn new_uuid() -> String {
    Uuid::new_v4().to_string()
}

fn first_non_empty(values: &[&str]) -> String {
    values
        .iter()
        .find(|v| !v.is_empty())
        .map(|v| (*v).to_string())
        .unwrap_or_default()
}

fn default_true() -> bool {
    true
}

/// uid 在 Go 里是 string；这里额外接受数字，便于兼容 Node 版写出的账号文件。
fn de_uid<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::String(s)) => s,
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct User {
    #[serde(default, deserialize_with = "de_uid")]
    pub uid: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nick_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub real_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stage_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subject_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub photo_url: String,
}

/// 落盘结构，字段与 Go 版 `accounts.Account` 的 JSON tag 一致。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<User>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub created_at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_used_at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

/// 加载时的宽松结构：enabled 缺失时默认 true。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountRow {
    #[serde(default)]
    id: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    user: Option<User>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    last_error: Option<String>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    last_used_at: String,
    #[serde(default)]
    source: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyAuth {
    #[serde(default)]
    token: String,
    #[serde(default)]
    user: Option<User>,
    #[serde(default)]
    saved_at: String,
    #[serde(default)]
    source: String,
}

/// 对外公开视图，字段与 Go 版 `accounts.PublicAccount` 完全一致。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PublicAccount {
    pub id: String,
    pub uid: String,
    pub nick_name: String,
    pub unit_name: String,
    pub stage_name: String,
    pub subject_name: String,
    pub photo_url: String,
    pub status: String,
    pub enabled: bool,
    pub token_tail: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub last_error: Option<String>,
}

impl Account {
    pub fn public(&self) -> PublicAccount {
        let (uid, nick_name, unit_name, stage_name, subject_name, photo_url) = match &self.user {
            Some(user) => (
                user.uid.clone(),
                first_non_empty(&[user.nick_name.as_str(), user.real_name.as_str()]),
                user.unit_name.clone(),
                user.stage_name.clone(),
                user.subject_name.clone(),
                user.photo_url.clone(),
            ),
            None => (
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
        };
        let status = if self.status.is_empty() {
            "ok".to_string()
        } else {
            self.status.clone()
        };
        let tail = if self.token.len() > 6 {
            self.token
                .get(self.token.len() - 6..)
                .map(|s| s.to_string())
                .unwrap_or_else(|| self.token.clone())
        } else {
            self.token.clone()
        };
        PublicAccount {
            id: self.id.clone(),
            uid,
            nick_name,
            unit_name,
            stage_name,
            subject_name,
            photo_url,
            status,
            enabled: self.enabled,
            token_tail: tail,
            created_at: self.created_at.clone(),
            last_used_at: if self.last_used_at.is_empty() {
                None
            } else {
                Some(self.last_used_at.clone())
            },
            last_error: self.last_error.clone().filter(|s| !s.is_empty()),
        }
    }
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// 原子写 accounts.json：先写临时文件，再 rename 覆盖（Windows 上 std::fs::rename 会替换已存在文件）。
fn write_accounts_file(file: &Path, accounts: &[Account]) -> Result<(), String> {
    let mut body = serde_json::to_vec_pretty(&json!({ "accounts": accounts }))
        .map_err(|e| format!("序列化账号池失败：{e}"))?;
    body.push(b'\n');
    let tmp = PathBuf::from(format!("{}.{}.tmp", file.display(), now_nanos()));
    if let Err(e) = fs::write(&tmp, &body) {
        let _ = fs::remove_file(&tmp);
        let hint = if e.kind() == std::io::ErrorKind::PermissionDenied {
            "。请确认程序不在低完整性/只读目录中运行，且当前用户可写该数据目录"
        } else {
            ""
        };
        return Err(format!("写入账号池失败（{}）：{e}{hint}", tmp.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    if let Err(e) = fs::rename(&tmp, file) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("保存账号池失败（{}）：{e}", file.display()));
    }
    Ok(())
}

fn load_accounts(dir: &Path, file: &Path) -> Result<Vec<Account>, String> {
    let mut accounts: Vec<Account> = Vec::new();
    match fs::read(file) {
        Ok(raw) => {
            let value: Value =
                serde_json::from_slice(&raw).map_err(|e| format!("accounts.json 解析失败：{e}"))?;
            // Go 的 json.Unmarshal 对顶层 null 不报错（视为零值），这里保持一致。
            let map = match value {
                Value::Object(map) => Some(map),
                Value::Null => None,
                _ => return Err("accounts.json 必须是 JSON 对象".to_string()),
            };
            match map.as_ref().and_then(|m| m.get("accounts")) {
                None | Some(Value::Null) => {}
                Some(Value::Array(items)) => {
                    for item in items {
                        // 与 Go 一致：单条记录格式异常或 token 为空时跳过，不影响其他账号。
                        let row: AccountRow = match serde_json::from_value(item.clone()) {
                            Ok(row) => row,
                            Err(_) => continue,
                        };
                        if row.token.is_empty() {
                            continue;
                        }
                        let mut acc = Account {
                            id: row.id,
                            token: row.token,
                            user: row.user,
                            enabled: row.enabled.unwrap_or(true),
                            status: row.status,
                            last_error: row.last_error,
                            created_at: row.created_at,
                            last_used_at: row.last_used_at,
                            source: row.source,
                        };
                        if acc.id.is_empty() {
                            acc.id = new_uuid();
                        }
                        if acc.status.is_empty() {
                            acc.status = "ok".to_string();
                        }
                        accounts.push(acc);
                    }
                }
                Some(_) => return Err("accounts.json 的 accounts 字段不是数组".to_string()),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }

    // 首次加载为空（或 accounts.json 里没有有效账号）时迁移旧版 auth.json。
    if accounts.is_empty() {
        if let Ok(raw) = fs::read(dir.join("auth.json")) {
            if let Ok(legacy) = serde_json::from_slice::<LegacyAuth>(&raw) {
                if !legacy.token.is_empty() {
                    let created_at = if legacy.saved_at.is_empty() {
                        now()
                    } else {
                        legacy.saved_at
                    };
                    accounts.push(Account {
                        id: new_uuid(),
                        token: legacy.token,
                        user: legacy.user,
                        enabled: true,
                        status: "ok".to_string(),
                        last_error: None,
                        created_at,
                        last_used_at: String::new(),
                        source: legacy.source,
                    });
                    let _ = write_accounts_file(file, &accounts);
                }
            }
        }
    }
    Ok(accounts)
}

pub struct AccountStore {
    #[allow(dead_code)]
    dir: PathBuf,
    file: PathBuf,
    accounts: Mutex<Vec<Account>>,
}

impl AccountStore {
    /// 加载 dataDir/accounts.json，必要时迁移 auth.json。
    pub fn open(data_dir: &str) -> Result<AccountStore, String> {
        let dir = if data_dir.is_empty() { "data" } else { data_dir };
        let dir_path = PathBuf::from(dir);
        fs::create_dir_all(&dir_path)
            .map_err(|e| format!("创建数据目录失败（{}）：{e}", dir_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir_path, fs::Permissions::from_mode(0o700));
        }
        let file = dir_path.join("accounts.json");
        let accounts = load_accounts(&dir_path, &file)?;
        // 启动自检：数据目录不可写时尽早报错，避免登录等操作先更新内存、落盘却静默失败。
        let probe = dir_path.join(format!(".write-probe-{}", now_nanos()));
        if let Err(e) = fs::write(&probe, b"ok") {
            let _ = fs::remove_file(&probe);
            return Err(format!(
                "数据目录不可写（{}）：{e}。请确认程序不在低完整性/只读目录中运行，且当前用户可写该数据目录",
                dir_path.display()
            ));
        }
        let _ = fs::remove_file(&probe);
        Ok(AccountStore {
            dir: dir_path,
            file,
            accounts: Mutex::new(accounts),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Account>> {
        self.accounts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn persist(&self, accounts: &[Account]) -> Result<(), String> {
        write_accounts_file(&self.file, accounts)
    }

    /// 全部账号的公开视图，保持插入顺序。
    pub fn list(&self) -> Vec<PublicAccount> {
        let accounts = self.lock();
        accounts.iter().map(|a| a.public()).collect()
    }

    /// 可用账号（enabled、status != "invalid"、token 非空），按 lastUsedAt 升序（LRU）。
    pub fn pick(&self) -> Vec<Account> {
        let accounts = self.lock();
        let mut out: Vec<Account> = accounts
            .iter()
            .filter(|a| a.enabled && a.status != "invalid" && !a.token.is_empty())
            .cloned()
            .collect();
        out.sort_by(|a, b| a.last_used_at.cmp(&b.last_used_at));
        out
    }

    /// enabled 账号数量。
    pub fn count_enabled(&self) -> usize {
        let accounts = self.lock();
        accounts.iter().filter(|a| a.enabled).count()
    }

    /// 按 uid（优先）或 token 更新 / 新增账号。
    pub fn upsert(&self, token: &str, user: Option<User>, source: &str) -> Result<PublicAccount, String> {
        let mut accounts = self.lock();
        let mut idx: Option<usize> = None;
        for (i, acc) in accounts.iter().enumerate() {
            if let (Some(new_user), Some(old_user)) = (user.as_ref(), acc.user.as_ref()) {
                if !new_user.uid.is_empty() && old_user.uid == new_user.uid {
                    idx = Some(i);
                    break;
                }
            }
            if acc.token == token {
                idx = Some(i);
                break;
            }
        }
        match idx {
            Some(i) => {
                let old = &accounts[i];
                let mut next = Account {
                    id: old.id.clone(),
                    token: token.to_string(),
                    user: user.clone(),
                    enabled: true,
                    status: "ok".to_string(),
                    last_error: None,
                    created_at: old.created_at.clone(),
                    last_used_at: old.last_used_at.clone(),
                    source: source.to_string(),
                };
                if next.user.is_none() {
                    next.user = old.user.clone();
                }
                if next.created_at.is_empty() {
                    next.created_at = now();
                }
                let view = next.public();
                let prev = accounts[i].clone();
                accounts[i] = next;
                if let Err(e) = self.persist(&accounts) {
                    accounts[i] = prev;
                    return Err(e);
                }
                Ok(view)
            }
            None => {
                let next = Account {
                    id: new_uuid(),
                    token: token.to_string(),
                    user,
                    enabled: true,
                    status: "ok".to_string(),
                    last_error: None,
                    created_at: now(),
                    last_used_at: String::new(),
                    source: source.to_string(),
                };
                let view = next.public();
                accounts.push(next);
                if let Err(e) = self.persist(&accounts) {
                    accounts.pop();
                    return Err(e);
                }
                Ok(view)
            }
        }
    }

    /// 按 id 修改一个账号并落盘；id 不存在时什么也不做。
    pub fn update<F: FnOnce(&mut Account)>(&self, id: &str, f: F) -> Result<(), String> {
        let mut accounts = self.lock();
        let snapshot = accounts.clone();
        let mut found = false;
        for acc in accounts.iter_mut() {
            if acc.id == id {
                f(acc);
                found = true;
                break;
            }
        }
        if !found {
            return Ok(());
        }
        if let Err(e) = self.persist(&accounts) {
            *accounts = snapshot;
            return Err(e);
        }
        Ok(())
    }

    /// 删除一个账号。
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut accounts = self.lock();
        let snapshot = accounts.clone();
        accounts.retain(|a| a.id != id);
        if let Err(e) = self.persist(&accounts) {
            *accounts = snapshot;
            return Err(e);
        }
        Ok(())
    }

    /// 清空账号池。
    pub fn clear(&self) -> Result<(), String> {
        let mut accounts = self.lock();
        let snapshot = accounts.clone();
        accounts.clear();
        if let Err(e) = self.persist(&accounts) {
            *accounts = snapshot;
            return Err(e);
        }
        Ok(())
    }

    /// 成功调用上游：status=ok，清空 lastError，记录 lastUsedAt。
    pub fn mark_used(&self, id: &str) -> Result<(), String> {
        self.update(id, |a| {
            a.status = "ok".to_string();
            a.last_error = None;
            a.last_used_at = now();
        })
    }

    /// 401 / 403：标记 invalid（不再被 Pick）。
    pub fn mark_invalid(&self, id: &str, message: &str) -> Result<(), String> {
        self.update(id, |a| {
            a.status = "invalid".to_string();
            a.last_error = Some(message.to_string());
            a.last_used_at = now();
        })
    }

    /// 429：标记 limited（仍可被选中）。
    pub fn mark_limited(&self, id: &str, message: &str) -> Result<(), String> {
        self.update(id, |a| {
            a.status = "limited".to_string();
            a.last_error = Some(message.to_string());
            a.last_used_at = now();
        })
    }
}

/// 拒绝会破坏 Cookie 头的 token（空、控制字符、非 ASCII、分号、引号、反斜杠）。
pub fn validate_token(token: &str) -> Result<(), String> {
    if token.is_empty() {
        return Err("token 不能为空".to_string());
    }
    for r in token.chars() {
        if r <= '\u{20}' || r >= '\u{7f}' || matches!(r, ';' | '"' | '\\') {
            return Err("token 格式不合法".to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yike2api-accounts-{}-{}", tag, new_uuid()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn user(uid: &str, nick: &str) -> User {
        User {
            uid: uid.to_string(),
            nick_name: nick.to_string(),
            ..User::default()
        }
    }

    #[test]
    fn persist_failure_rolls_back_in_memory_changes() {
        let dir = temp_dir("rollback");
        let store = AccountStore::open(dir.to_str().unwrap()).unwrap();
        let acc = store.upsert("tok-ok", Some(user("u-ok", "K")), "manual").unwrap();

        // 把 accounts.json 替换成同名目录，让 rename 覆盖失败；
        // 临时文件仍能写入，从而触发“保存账号池失败”并验证内存回滚。
        fs::remove_file(dir.join("accounts.json")).unwrap();
        fs::create_dir(dir.join("accounts.json")).unwrap();

        let err = store
            .upsert("tok-new", Some(user("u-new", "N")), "manual")
            .unwrap_err();
        assert!(err.contains("保存账号池失败"), "unexpected error: {err}");
        assert_eq!(store.list().len(), 1, "新增账号落盘失败必须回滚");
        assert_eq!(store.list()[0].uid, "u-ok");

        let err = store
            .update(&acc.id, |a| a.status = "disabled".to_string())
            .unwrap_err();
        assert!(err.contains("保存账号池失败"), "unexpected error: {err}");
        assert_eq!(store.list()[0].status, "ok", "update 落盘失败必须回滚");

        let err = store.remove(&acc.id).unwrap_err();
        assert!(err.contains("保存账号池失败"), "unexpected error: {err}");
        assert_eq!(store.list().len(), 1, "remove 落盘失败必须回滚");

        let err = store.clear().unwrap_err();
        assert!(err.contains("保存账号池失败"), "unexpected error: {err}");
        assert_eq!(store.list().len(), 1, "clear 落盘失败必须回滚");
    }

    #[test]
    fn store_lifecycle() {
        let dir = temp_dir("lifecycle");
        let store = AccountStore::open(dir.to_str().unwrap()).unwrap();
        let acc = store.upsert("tok1", Some(user("u1", "A")), "test").unwrap();
        assert_eq!(acc.uid, "u1");
        assert_eq!(acc.token_tail, "tok1");
        assert!(acc.enabled);
        assert!(acc.last_used_at.is_none());
        assert!(acc.last_error.is_none());

        let acc = store.upsert("tok1", Some(user("u1", "B")), "test").unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(acc.nick_name, "B");

        // token 变更但 uid 相同 -> 仍更新同一账号
        let acc = store.upsert("tok2", Some(user("u1", "B")), "test").unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(acc.token_tail, "tok2");

        store.mark_used(&acc.id).unwrap();
        let picked = store.pick();
        assert_eq!(picked.len(), 1);
        assert!(!picked[0].last_used_at.is_empty());

        store.mark_invalid(&acc.id, "HTTP 401").unwrap();
        assert!(store.pick().is_empty());
        let view = store.list();
        assert_eq!(view[0].status, "invalid");
        assert_eq!(view[0].last_error.as_deref(), Some("HTTP 401"));

        // 持久化后重新加载
        let store2 = AccountStore::open(dir.to_str().unwrap()).unwrap();
        let list = store2.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, "invalid");
        assert_eq!(list[0].token_tail, "tok2");

        store2.mark_limited(&acc.id, "HTTP 429").unwrap();
        assert_eq!(store2.pick().len(), 1);
        assert_eq!(store2.list()[0].status, "limited");

        store2.remove(&acc.id).unwrap();
        assert!(store2.list().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upsert_by_token_when_user_missing() {
        let dir = temp_dir("token");
        let store = AccountStore::open(dir.to_str().unwrap()).unwrap();
        store.upsert("same-token", Some(user("u1", "A")), "test").unwrap();
        // 没有 uid 时回退到 token 匹配
        let acc = store.upsert("same-token", None, "manual").unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(acc.uid, "u1");
        assert_eq!(acc.nick_name, "A");
        assert!(acc.last_error.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_auth_migration() {
        let dir = temp_dir("legacy");
        let legacy = json!({
            "token": "legacy-token",
            "savedAt": "2026-01-01T00:00:00.000Z",
            "user": {"uid": "u9", "nickName": "Legacy"}
        });
        fs::write(dir.join("auth.json"), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let store = AccountStore::open(dir.to_str().unwrap()).unwrap();
        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].uid, "u9");
        assert_eq!(list[0].token_tail, "-token");
        assert_eq!(list[0].created_at, "2026-01-01T00:00:00.000Z");
        assert!(dir.join("accounts.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_skips_broken_rows_and_defaults_enabled() {
        let dir = temp_dir("rows");
        let body = json!({
            "accounts": [
                {"id": "", "token": "abc", "user": {"uid": 12345, "nickName": "N"}, "status": ""},
                {"token": ""},
                "garbage",
                {"id": "fixed", "token": "zzzzzzzz", "enabled": false, "status": "limited"}
            ]
        });
        fs::write(dir.join("accounts.json"), serde_json::to_vec(&body).unwrap()).unwrap();
        let store = AccountStore::open(dir.to_str().unwrap()).unwrap();
        let list = store.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].uid, "12345");
        assert_eq!(list[0].status, "ok");
        assert!(list[0].enabled);
        assert!(!list[0].id.is_empty());
        assert_eq!(list[1].id, "fixed");
        assert!(!list[1].enabled);
        assert_eq!(list[1].status, "limited");
        assert_eq!(list[1].token_tail, "zzzzzz");
        // disabled 账号不参与 Pick
        assert_eq!(store.pick().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pick_orders_by_last_used_at_stable() {
        let dir = temp_dir("pick");
        let store = AccountStore::open(dir.to_str().unwrap()).unwrap();
        let a = store.upsert("token-a", Some(user("ua", "A")), "t").unwrap();
        let b = store.upsert("token-b", Some(user("ub", "B")), "t").unwrap();
        let c = store.upsert("token-c", Some(user("uc", "C")), "t").unwrap();
        // 空 lastUsedAt 排在最前，插入顺序稳定
        let ids: Vec<String> = store.pick().into_iter().map(|x| x.id).collect();
        assert_eq!(ids, vec![a.id.clone(), b.id.clone(), c.id.clone()]);
        store.mark_used(&a.id).unwrap();
        let ids: Vec<String> = store.pick().into_iter().map(|x| x.id).collect();
        assert_eq!(ids, vec![b.id.clone(), c.id.clone(), a.id.clone()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_token_rules() {
        assert!(validate_token("ok-token_123").is_ok());
        assert_eq!(validate_token("").unwrap_err(), "token 不能为空");
        assert_eq!(validate_token("bad token").unwrap_err(), "token 格式不合法");
        assert_eq!(validate_token("bad;token").unwrap_err(), "token 格式不合法");
        assert_eq!(validate_token("bad\"token").unwrap_err(), "token 格式不合法");
        assert_eq!(validate_token("中文").unwrap_err(), "token 格式不合法");
    }

    #[test]
    fn now_format_matches_go_layout() {
        let s = now();
        assert_eq!(s.len(), 24, "unexpected timestamp: {s}");
        assert!(s.ends_with('Z'));
        assert_eq!(&s[4..5], "-");
        assert_eq!(&s[10..11], "T");
        assert_eq!(&s[19..20], ".");
        assert_eq!(new_uuid().len(), 36);
    }
}
