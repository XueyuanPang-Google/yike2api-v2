//! C ABI（Windows 由 C# P/Invoke 加载 yike2api.dll；其它平台同样可用）。
//!
//! - `yike2api_start(config_json)`：成功返回 NULL，失败返回错误字符串（需 yike2api_free）。
//! - `yike2api_stop()`：成功返回 NULL，失败返回错误字符串。
//! - `yike2api_status()`：返回状态 JSON 字符串（需 yike2api_free）。
//! - `yike2api_free(ptr)`：释放以上函数返回的字符串。

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn into_c_string(text: String) -> *mut c_char {
    match CString::new(text) {
        Ok(cstr) => cstr.into_raw(),
        Err(e) => {
            // 字符串里含 NUL 时去掉 NUL 再返回，避免把错误信息吞掉。
            let mut bytes = e.into_vec();
            bytes.retain(|b| *b != 0);
            CString::new(bytes)
                .map(|cstr| cstr.into_raw())
                .unwrap_or(std::ptr::null_mut())
        }
    }
}

/// 启动网关。成功返回 NULL，失败返回错误字符串。
///
/// # Safety
/// `config_json` 必须是有效的以 NUL 结尾的 UTF-8 字符串指针（可为 NULL，表示空配置）。
#[no_mangle]
pub unsafe extern "C" fn yike2api_start(config_json: *const c_char) -> *mut c_char {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if config_json.is_null() {
            return crate::start("");
        }
        let raw = unsafe { CStr::from_ptr(config_json) };
        match raw.to_str() {
            Ok(text) => crate::start(text),
            Err(_) => Err("配置不是合法的 UTF-8".to_string()),
        }
    }));
    match result {
        Ok(Ok(())) => std::ptr::null_mut(),
        Ok(Err(e)) => into_c_string(e),
        Err(_) => into_c_string("内部错误：启动过程中发生 panic".to_string()),
    }
}

/// 停止网关。成功返回 NULL（未运行时同样返回 NULL）。
#[no_mangle]
pub extern "C" fn yike2api_stop() -> *mut c_char {
    match catch_unwind(AssertUnwindSafe(crate::stop)) {
        Ok(()) => std::ptr::null_mut(),
        Err(_) => into_c_string("内部错误：停止过程中发生 panic".to_string()),
    }
}

/// 返回状态 JSON（调用方负责用 yike2api_free 释放）。
#[no_mangle]
pub extern "C" fn yike2api_status() -> *mut c_char {
    match catch_unwind(AssertUnwindSafe(crate::status)) {
        Ok(json) => into_c_string(json),
        Err(_) => into_c_string("{\"running\":false}".to_string()),
    }
}

/// 释放 yike2api_start / yike2api_stop / yike2api_status 返回的字符串。NULL 安全。
///
/// # Safety
/// `ptr` 必须是由本模块返回且尚未释放的指针，或 NULL。
#[no_mangle]
pub unsafe extern "C" fn yike2api_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_roundtrip_and_free() {
        let ptr = yike2api_status();
        assert!(!ptr.is_null());
        let text = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_string();
        assert!(text.starts_with('{'));
        unsafe { yike2api_free(ptr) };
        // NULL 安全
        unsafe { yike2api_free(std::ptr::null_mut()) };
    }

    #[test]
    fn start_with_null_uses_defaults_but_fails_on_busy_or_invalid_config() {
        // 非法 UTF-8 指针内容无法在 Rust 字符串字面量里构造；这里只验证非法 JSON 配置返回错误字符串。
        let bad = CString::new("{not json").unwrap();
        let ptr = unsafe { yike2api_start(bad.as_ptr()) };
        assert!(!ptr.is_null());
        let text = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_string();
        assert!(!text.is_empty());
        unsafe { yike2api_free(ptr) };
        // 注意：这里不调用 yike2api_stop()，避免与 lib.rs 里使用全局实例的测试并发互相干扰。
    }

    #[test]
    fn into_c_string_strips_nul() {
        let ptr = into_c_string("a\0b".to_string());
        assert!(!ptr.is_null());
        let text = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_string();
        assert_eq!(text, "ab");
        unsafe { yike2api_free(ptr) };
    }
}
