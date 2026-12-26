# yike2api-v2

极致轻量重写版 yike2api：**Rust 核心 + WinUI 3（Windows，C# P/Invoke）+ Material 3（Android，Kotlin XML Views + JNI）**。

- Windows：WinUI 3 应用进程内直接加载 `yike2api.dll`（Rust cdylib），无 sidecar、无额外进程。
- Android：Kotlin + XML Views + Material Components 3，前台服务进程内通过 JNI 调用 `libyike2api.so`，无 gomobile、无 Compose、仅 arm64-v8a + R8。
- 同一套 Rust 核心同时提供 CLI（serve/login/status/models/token/logout）与 C ABI / JNI 入口。
- 所有编译在 GitHub Actions 完成，不在本机编译。

## 架构

```
                 ┌─────────────────────────────────────┐
                 │        Rust 核心 (rust/)             │
                 │  OpenAI 兼容 /v1/* + 管理 /api/*     │
                 │  登录 / 账号池 / SSE / 审核重试       │
                 └───────┬─────────────────────┬───────┘
           C ABI (yike2api.dll)          JNI (libyike2api.so)
                 │                     │
      ┌──────────▼──────────┐   ┌──────▼──────────────────┐
      │ WinUI 3 (C#)        │   │ Android Kotlin + MD3    │
      │ 进程内启动核心        │   │ 前台服务常驻 + Keystore? │
      └─────────────────────┘   └─────────────────────────┘
```

## 目录

```
rust/                   Rust 核心（cdylib + rlib + CLI）
apps/windows/           WinUI 3 C# 应用（P/Invoke 加载 yike2api.dll）
apps/android/           Kotlin + XML Views + Material 3 应用（JNI）
.github/workflows/      CI：Rust 测试、Windows 构建、Android 构建
```

## Rust 核心接口

```c
char *yike2api_start(const char *config_json); // 成功返回 NULL，失败返回错误字符串
char *yike2api_stop(void);
char *yike2api_status(void);                   // JSON
void  yike2api_free(char *ptr);
```

Android JNI 类 `tool.yike2api.v2.NativeGateway`：`start(String): String`、`stop(): String`、`status(): String`。

配置 JSON（camelCase）：`dataDir`、`host`、`port`、`apiKey`、`defaultModel`、`upstreamBase`、`moderationRetry` 等；环境变量同旧版：`YIKE_DATA_DIR`、`HOST`、`PORT`、`YIKE_API_KEY`、`YIKE_MODEL`、`YIKE_UPSTREAM`、`YIKE_MODERATION_RETRY`。

## 行为约定

- 上游：`https://easywork-ai-server.seewo.com/agent-work-ai/v1/ai`，Cookie `x-auth-token=...; x-auth-app=EasiNote5`，UA `Yike/1.0.1.3167 (Windows NT 10.0; Win64; x64)`；上游只接受 `stream=true`，非流式由核心聚合。
- 账号文件 `accounts.json` 与旧 Node/Go 版兼容，首次启动可迁移旧 `auth.json`。
- 审核重试：识别 `chatcmpl-safety-*` / `resp_safety-*` 零 token 拒答和 400 审核错误；重试阶梯为 `""`（空 user 消息）→ `"。"` → `"continue"`，默认 2 次，`YIKE_MODERATION_RETRY=0` 关闭。流式在首包判断，客户端不会看到被丢弃的拒答。
- 管理 API：`/health`、`/api/status`、`/api/models`、`/api/login*`、`/api/accounts*`、`/api/verify`、`/api/token`、`/api/logout`；`/v1/*` 在 `apiKey` 非空时校验 Bearer 或 `x-api-key`。

## 构建（GitHub Actions）

推送 `main` 或手动触发 `.github/workflows/ci.yml`：

- `rust`：`cargo test` + `cargo build --release`
- `windows`：Rust 生成 `yike2api.dll` → `dotnet build` WinUI 3 应用 → 上传产物
- `android`：Rust 交叉编译 `arm64-v8a` `.so` → Gradle `assembleDebug` → 上传 APK

Windows 应用为 framework-dependent（需要 .NET 10 Desktop Runtime 与 Windows App Runtime）；如要自包含可改 csproj 的 `SelfContained` / `WindowsAppSDKSelfContained`。

## 说明

本项目仅用于本机学习、协议研究与个人效率工具；上游接口为逆向所得，请遵守希沃服务条款，不要用于账号共享、转售或大规模滥用。
