# yike2api-v2

极致轻量重写版 yike2api：**Rust 核心 + WinUI 3（Windows，C# P/Invoke）+ Material 3 Expressive（Android，Jetpack Compose + JNI）**。

- Windows：WinUI 3 应用进程内直接加载 `yike2api.dll`（Rust cdylib），无 sidecar、无额外进程。
- Android：Kotlin + Jetpack Compose + Material 3 Expressive，前台服务进程内通过 JNI 调用 `libyike2api.so`，仅 arm64-v8a + R8，使用 AOSP testkey 签名。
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

配置 JSON（camelCase）：`dataDir`、`host`、`port`、`apiKey`、`apiKeys`、`defaultModel`、`upstreamBase`、`moderationRetry` 等；环境变量同旧版：`YIKE_DATA_DIR`、`HOST`、`PORT`、`YIKE_API_KEY`、`YIKE_API_KEYS`（逗号分隔多 Key）、`YIKE_MODEL`、`YIKE_UPSTREAM`、`YIKE_MODERATION_RETRY`。

## 行为约定

- 上游：`https://easywork-ai-server.seewo.com/agent-work-ai/v1/ai`，Cookie `x-auth-token=...; x-auth-app=EasiNote5`，UA `Yike/1.0.1.3167 (Windows NT 10.0; Win64; x64)`；上游只接受 `stream=true`，非流式由核心聚合。
- 账号文件 `accounts.json` 与旧 Node/Go 版兼容，首次启动可迁移旧 `auth.json`。
- 审核重试：识别 `chatcmpl-safety-*` / `resp_safety-*` 零 token 拒答和 400 审核错误；重试阶梯为 `""`（空 user 消息）→ `"。"` → `"continue"`，默认 2 次，`YIKE_MODERATION_RETRY=0` 关闭。流式在首包判断，客户端不会看到被丢弃的拒答。
- 管理 API：`/health`、`/api/status`、`/api/models`（`?refresh=true` 强制同步）、`/api/login*`、`/api/accounts*`、`/api/verify`、`/api/token`、`/api/logout`；`/api/token` 可导入 `x-auth-token` 并以用户信息接口验证。
- 多 API Key：`/v1/*` 在配置了 `apiKey` 或 `apiKeys` 时校验 `Authorization: Bearer` 或 `x-api-key`，任一启用的 Key 匹配即通过；Windows 端「API Key」页可新建、复制、启停、删除 `sk-yike-*` 密钥，并自动重启网关生效。
- 监听与同步：Windows 设置页可在 `127.0.0.1` 与 `0.0.0.0` 间切换（自动重启并显示本机/局域网地址）；模型页支持手动从上游同步模型。
- 隐私：Windows「关于」页内置隐私协议（仓库根目录 `PRIVACY.md`）。凭据与设置仅保存在本机 `%LOCALAPPDATA%\yike2api`，不经过任何自建中转服务器。

## 构建（GitHub Actions）

推送 `main` 或手动触发 `.github/workflows/ci.yml`：

- `rust`：`cargo test` + `cargo build --release`（含多 Key 鉴权、审核 400 与「抱歉」拒答重试测试）
- `windows`：Rust 生成 `yike2api.dll` → `dotnet build` WinUI 3 应用 → 在 `windows-latest` 上运行 UI 冒烟（启动/停止、Key 鉴权、新建 Key、模型同步、关于/隐私、127.0.0.1 与 0.0.0.0 监听、截图）→ 上传产物
- `android`：Rust 交叉编译 `arm64-v8a` `.so` → Gradle `assembleDebug` → 上传 APK

Windows 应用为 framework-dependent（需要 .NET 10 Desktop Runtime 与 Windows App Runtime）；如要自包含可改 csproj 的 `SelfContained` / `WindowsAppSDKSelfContained`。

## 说明

本项目仅用于本机学习、协议研究与个人效率工具；上游接口为逆向所得，请遵守希沃服务条款，不要用于账号共享、转售或大规模滥用。
