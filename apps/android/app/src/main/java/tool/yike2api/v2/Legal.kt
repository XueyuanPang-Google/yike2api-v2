package tool.yike2api.v2

object LegalTexts {
    const val TERMS = """
yike2api 用户协议

1. 本应用是第三方开源的本地网关工具，与希沃（Seewo）官方没有任何关联、合作或授权关系。
2. 本应用仅用于本机学习、协议研究和个人效率用途。不得用于商业转售、账号共享、批量注册或其他违法违规用途。
3. 本应用不提供任何官方账号、额度或节点服务。你需要自行通过合法途径获取账号，并遵守希沃服务条款。
4. 本应用通过逆向研究得到的上游接口转发请求，可能随时因上游变更而失效；使用非官方客户端可能触发风控、限流或封禁，相关风险由使用者自行承担。
5. 请优先使用小号，不要使用主账号或重要账号。因使用本应用造成的账号损失、数据丢失或其他后果，开发者不承担责任。
6. 使用本应用即表示你已理解并接受以上条款。如不同意，请立即退出并卸载本应用。
""".trimIndent()

    const val PRIVACY = """
yike2api 隐私政策

1. 本应用不提供云端服务，不收集、不上传、不出售你的个人信息，也没有自建的统计或广告 SDK。
2. 你的希沃账号 token、登录凭据和应用设置仅保存在本机应用私有目录（/data/data/tool.yike2api）。卸载应用会一并删除。
3. 模型调用请求由本机直接发往你配置的希沃上游服务，不经过开发者或第三方中转；上游如何处理数据受其自身隐私政策约束。
4. 登录二维码：只有在你点击保存或跳转希沃白板/微信时才会写入相册或剪贴板；从外部应用返回本应用后，会自动删除保存的二维码图片并清空当前二维码。
5. 权限用途：网络（连接上游与本机网关）、通知（保持前台服务常驻）、忽略电池优化（避免后台被系统杀死）、相册（仅在你主动保存登录二维码时写入）。
6. 如需清除全部本地数据，请在系统设置中清除本应用数据或卸载本应用。
""".trimIndent()

    const val LICENSES = """
开源许可

• Rust 核心：yike2api-v2 Rust core（本项目）
• Android UI：Jetpack Compose、Material 3 Expressive、MaterialKolor（Apache-2.0）
• 网络与二维码：OkHttp（Apache-2.0）、ZXing Core（Apache-2.0）
• 字体：Google Sans Flex、Noto Sans SC（SIL Open Font License 1.1）
• 图标：Material Icons（Apache-2.0）
• 厂商标志：LobeHub Icons（MIT）与 Simple Icons（CC0）；DeepSeek、Qwen、腾讯混元、OpenAI、Google Gemini、Anthropic Claude、智谱、豆包、Coze、Kimi、xAI、MiniMax、Meta 等品牌标志与商标归各自所有者所有

本项目为学习与协议研究用途，与希沃官方无关。
""".trimIndent()
}

const val GITHUB_URL = "https://github.com/XueyuanPang-Google/yike2api-v2"
