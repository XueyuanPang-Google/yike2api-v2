//! Android JNI 桥（仅在 target_os = "android" 时编译）。
//!
//! Kotlin 侧（tool.yike2api.v2.NativeGateway）：
//! ```kotlin
//! object NativeGateway {
//!     init { System.loadLibrary("yike2api") }
//!     @JvmStatic external fun start(configJson: String): String
//!     @JvmStatic external fun stop(): String
//!     @JvmStatic external fun status(): String
//! }
//! ```
//! start 成功返回空串，失败返回错误信息；stop 返回空串；status 返回 JSON。

use std::panic::{catch_unwind, AssertUnwindSafe};

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;

fn to_jstring(env: &mut JNIEnv, text: &str) -> jstring {
    match env.new_string(text) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_tool_yike2api_v2_NativeGateway_start<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    config: JString<'local>,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        // 先把 Java 字符串转成 Rust String，结束对 env 的借用，再在错误分支里使用 env。
        let json: Result<String, _> = env.get_string(&config).map(|s| s.into());
        let json = match json {
            Ok(json) => json,
            Err(e) => return to_jstring(&mut env, &format!("读取配置失败：{e}")),
        };
        match crate::start(&json) {
            Ok(()) => to_jstring(&mut env, ""),
            Err(e) => to_jstring(&mut env, &e),
        }
    }));
    match result {
        Ok(ptr) => ptr,
        Err(_) => to_jstring(&mut env, "内部错误：启动过程中发生 panic"),
    }
}

#[no_mangle]
pub extern "system" fn Java_tool_yike2api_v2_NativeGateway_stop<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(crate::stop));
    match result {
        Ok(()) => to_jstring(&mut env, ""),
        Err(_) => to_jstring(&mut env, "内部错误：停止过程中发生 panic"),
    }
}

#[no_mangle]
pub extern "system" fn Java_tool_yike2api_v2_NativeGateway_status<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let json = catch_unwind(AssertUnwindSafe(crate::status))
        .unwrap_or_else(|_| "{\"running\":false}".to_string());
    to_jstring(&mut env, &json)
}
