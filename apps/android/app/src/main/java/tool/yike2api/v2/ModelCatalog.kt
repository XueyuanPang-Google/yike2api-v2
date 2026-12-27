package tool.yike2api.v2

data class ModelRow(
    val id: String,
    val provider: String,
    val contextLength: String,
    val description: String,
    val providerColor: Long,
    val logoRes: Int = 0,
)

data class ModelMeta(
    val provider: String,
    val contextLength: String,
    val description: String,
    val color: Long,
    val logoRes: Int = 0,
)

object ModelCatalog {
    fun info(id: String, ownedBy: String = ""): ModelMeta {
        val lower = id.lowercase()
        val owner = ownedBy.lowercase()
        fun m(provider: String, ctx: String, desc: String, color: Long, logoRes: Int) =
            ModelMeta(provider, ctx, desc, color, logoRes)
        return when {
            lower.startsWith("deepseek") || owner == "deepseek" ->
                m("DeepSeek", "1M", "DeepSeek 通用对话模型，擅长推理与代码", 0xFF4D6BFE, R.drawable.ic_vendor_deepseek)
            lower.startsWith("hy") || lower.contains("hunyuan") || owner in setOf("hunyuan", "tencent", "tencent-hunyuan") ->
                m("腾讯混元", "1M", "混元 Hy 系列模型，支持多模态与长上下文", 0xFF0055E9, R.drawable.ic_vendor_hunyuan)
            lower.contains("qwen") || lower.contains("qianwen") || owner in setOf("qwen", "alibaba", "aliyun") ->
                m("通义千问", "128K", "通义千问模型，中文理解与通用问答", 0xFF615CED, R.drawable.ic_vendor_qwen)
            lower.startsWith("gpt") || lower.startsWith("o1") || lower.startsWith("o3") || lower.startsWith("o4") || lower.contains("chatgpt") || owner == "openai" ->
                m("OpenAI", "128K", "OpenAI 通用模型，适合推理与工具调用", 0xFF10A37F, R.drawable.ic_vendor_openai)
            lower.contains("gemini") || owner == "google" ->
                m("Google", "1M", "Gemini 多模态模型，长上下文", 0xFF4285F4, R.drawable.ic_vendor_google)
            lower.contains("claude") || owner == "anthropic" ->
                m("Anthropic", "200K", "Claude 模型，擅长长文与代码", 0xFFD97757, R.drawable.ic_vendor_anthropic)
            lower.contains("glm") || lower.contains("zhipu") || owner in setOf("zhipu", "zhipuai", "bigmodel", "thudm") ->
                m("智谱 AI", "128K", "GLM 系列模型，中文通用对话", 0xFF3859FF, R.drawable.ic_vendor_zhipu)
            lower.contains("doubao") || lower.startsWith("seed-") || owner in setOf("doubao", "volcengine", "bytedance") ->
                m("豆包", "256K", "豆包大模型，通用对话与创作", 0xFF1664FF, R.drawable.ic_vendor_doubao)
            lower.contains("coze") || owner == "coze" ->
                m("扣子 Coze", "1M", "Coze 智能体模型，通用对话与工具调用", 0xFF4D53E8, R.drawable.ic_vendor_coze)
            lower.contains("kimi") || lower.contains("moonshot") || owner in setOf("kimi", "moonshot") ->
                m("Kimi", "256K", "Kimi 长上下文模型", 0xFF303030, R.drawable.ic_vendor_kimi)
            lower.contains("grok") || owner in setOf("xai", "x-ai") ->
                m("xAI", "128K", "Grok 通用模型", 0xFF202020, R.drawable.ic_vendor_xai)
            lower.contains("minimax") || owner == "minimax" ->
                m("MiniMax", "1M", "MiniMax 多模态模型", 0xFFE95A5A, R.drawable.ic_vendor_minimax)
            lower.contains("llama") || owner in setOf("meta", "meta-llama") ->
                m("Meta", "128K", "Llama 开源模型", 0xFF0866FF, R.drawable.ic_vendor_meta)
            else ->
                m(ownedBy.ifEmpty { "其他" }, "—", "通用模型 · 点击复制模型 ID", 0xFF6B7280, 0)
        }
    }
}
