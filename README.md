# yike2api-v2

重写版 yike2api：一套 Go 核心，Windows 用 WinUI 3，Android 用 Compose Material 3，并且 Android 端**脱离电脑独立常驻**（通过 gomobile 把 Go 核心嵌进 AAR）。

## 架构

```
                    ┌─────────────────────────────┐
                    │   Go 核心 (本仓库)           │
                    │  /v1/*  OpenAI 兼容 API     │
                    │  /api/* 本地管理 API         │
                    │  登录 / 账号池 / SSE / 审核重试│
                    └──────────┬──────────────────┘
         Windows sidecar exe   │   gomobile AAR (Android 进程内)
         ┌─────────────────────┴─────────────────────┐
   ┌─────▼─────────────┐                     ┌─────────▼─────────────┐
   │ WinUI 3 (C#)      │                     │ Compose MD3 (Kotlin)  │
   │ 管理核心、二维码、日志 │                     │ 前台服务常驻 + Keystore │
   └───────────────────┘                     └───────────────────────┘
```

- 核心是 headless 的：两个 UI 都只通过 `http://127.0.0.1:<port>` 的 `/v1/*` 与 `/api/*` 交互。
- 账号数据沿用 Node 版 `accounts.json` 格式，可直接迁移；首次启动也会迁移旧版 `auth.json`。
- 审核重试：识别上游 `chatcmpl-safety-*` / `resp_safety-*` 零 token 拒答和 400 审核错误，默认先追加**空 user 消息**重试，再追加 `。`，最后 `continue`，可用 `YIKE_MODERATION_RETRY` 调整（0 关闭）。

## 当前状态

已实现（Go 核心）：

- 扫码登录：`/api/login` + 轮询 + `SaveToken`（`yike2api login` 终端也可用，输出二维码链接）
- 账号池：LRU 选号、401/403 标 invalid、429 标 limited、成功标记 ok
- `/v1/models`（60s 缓存 + `models.json` 离线兜底）、`/v1/models/{id}`
- `/v1/chat/completions`、`/v1/responses`（上游强制 `stream=true`，非流式本地聚合）
- 流式 SSE 透传；首包检测上游错误与安全拒答；非流式聚合后同样检测
- 本地 API Key（Bearer / x-api-key，可选）、CORS、64MB 请求体限制
- 管理 API：`/health`、`/api/status`、`/api/models`、`/api/login*`、`/api/accounts*`、`/api/verify`、`/api/token`、`/api/logout`
- gomobile 入口：`mobile.Start(configJSON)` / `Stop()` / `Status()`
- 测试：`go test ./...`（含模拟上游的审核重试集成测试）；已用真实上游在 8792 端口做过端到端验证

待做：

- `apps/windows/` WinUI 3 壳（管理核心进程、二维码、账号池、日志、托盘/自启）
- `apps/android/` Compose MD3 壳（前台服务、Keystore、gomobile AAR、开机自启/电池优化引导）
- 二维码图片生成（当前 `qrDataUrl` 为空，由客户端根据 `qrData` 生成）
- 用量统计、面板鉴权、自动更新、CI 打包

## 目录

```
cmd/yike2api/         CLI 入口（serve/login/status/models/token/logout）
internal/config/      环境变量 / JSON 配置
internal/accounts/    accounts.json 账号池（与 Node 版兼容）
internal/yike/        希沃协议：auth、upstream、sse、aggregate、moderation
internal/server/      HTTP API（OpenAI 兼容 + 管理 API）
mobile/               gomobile 入口（Android 进程内启动核心）
```

## 构建与测试

需要 Go 1.24+。本机便携工具链位于 `E:\Workspace\tools\go`（Go 1.27.5），因为默认缓存目录不可写，建议显式设置：

```powershell
$env:Path = 'E:\Workspace\tools\go\bin;' + $env:Path
$env:GOCACHE = 'E:\Workspace\.cache\go-build'
$env:GOPATH = 'E:\Workspace\.cache\gopath'
$env:TMP = 'E:\Workspace\.cache\tmp'
$env:TEMP = 'E:\Workspace\.cache\tmp'

go build -o bin\yike2api.exe ./cmd/yike2api
go test ./...
```

## 客户端构建

Windows（需 .NET 10 SDK；本机便携版在 `E:\Workspace\tools\dotnet`）：

```powershell
$env:DOTNET_CLI_HOME='E:\Workspace\.cache\dotnet-home'
$env:NUGET_PACKAGES='E:\Workspace\.cache\nuget'
$env:TMP='E:\Workspace\.cache\tmp'
$env:TEMP='E:\Workspace\.cache\tmp'
go build -o bin\yike2api.exe ./cmd/yike2api
& 'E:\Workspace\tools\dotnet\dotnet.exe' build apps\windows\Yike2Api.Windows\Yike2Api.Windows.csproj -c Release -p:Platform=x64 -r win-x64
```

产物：`apps/windows/Yike2Api.Windows/bin/x64/Release/net10.0-windows10.0.19041.0/win-x64/Yike2Api.Windows.exe`，同目录的 `core\yike2api.exe` 为 sidecar。应用自包含 .NET 运行时与 Windows App SDK。

Android（需 JDK 17、Android SDK 35、NDK 27；CI 会自动安装）：

```bash
go install golang.org/x/mobile/cmd/gomobile@latest
export PATH="$PATH:$(go env GOPATH)/bin"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.2.12479018"
gomobile init
mkdir -p apps/android/app/libs
gomobile bind -target=android -androidapi 26 -o apps/android/app/libs/yike2api.aar ./mobile
cd apps/android && gradle assembleDebug
```

CI 配置见 `.github/workflows/ci.yml`（core / windows / android 三个 job）。

## 运行

```powershell
$env:YIKE_DATA_DIR = 'E:\Workspace\yike2api\dist\yike2api-0.1.0-win-x64\data'  # 复用现有账号
$env:PORT = '8792'
.\bin\yike2api.exe serve
```

常用环境变量：

| 变量 | 默认 | 说明 |
| --- | --- | --- |
| `PORT` | `8789` | 监听端口 |
| `HOST` | `127.0.0.1` | 监听地址；非本机地址必须设置 `YIKE_API_KEY` |
| `YIKE_DATA_DIR` | `data` | 账号与模型缓存目录 |
| `YIKE_API_KEY` | 空 | `/v1/*` 的 Bearer 鉴权 |
| `YIKE_MODEL` | 空 | 默认模型 |
| `YIKE_UPSTREAM` | 希沃生产上游 | 覆盖上游地址 |
| `YIKE_MODERATION_RETRY` | `2` | 安全拒答重试次数，`0` 关闭 |

## Android 嵌入（下一步）

```bash
go install golang.org/x/mobile/cmd/gomobile@latest
gomobile init
gomobile bind -target=android -androidapi 26 -o yike2api.aar ./mobile
```

Kotlin 侧调用：

```kotlin
mobile.Mobile.start("{\"dataDir\":\"...\",\"port\":8789,\"host\":\"127.0.0.1\"}")
mobile.Mobile.status()
mobile.Mobile.stop()
```

Android 端必须用前台服务常驻，并把 `dataDir` 指向应用私有目录。

## 说明

本项目仅用于本机学习、协议研究与个人效率工具；上游接口为逆向所得，请遵守希沃服务条款，不要用于账号共享、转售或大规模滥用。
