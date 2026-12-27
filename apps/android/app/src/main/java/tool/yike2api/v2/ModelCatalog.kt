package tool.yike2api.v2

data class ModelRow(
    val id: String,
    val provider: String,
    val contextLength: String,
    val description: String,
    val providerColor: Long,
)

data class ModelMeta(val provider: String, val contextLength: String, val description: String, val color: Long)

object ModelCatalog {
    fun info(id: String, ownedBy: String = ""): ModelMeta {
        val lower = id.lowercase()
        fun m(provider: String, ctx: String, desc: String, color: Long) = ModelMeta(provider, ctx, desc, color)
        return when {
            lower.startsWith("deepseek") -> m("DeepSeek", "1M", "DeepSeek 通用对话模型，擅长推理与代码", 0xFF4D6BFE)
            lower.contains("qwen") || lower.startsWith("hy3") || lower.contains("qianwen") -> m("通义千问", "128K", "通义千问模型，中文理解与通用问答", 0xFF615CED)
            lower.startsWith("gpt") || lower.startsWith("o1") || lower.startsWith("o3") || lower.startsWith("o4") || lower.contains("chatgpt") -> m("OpenAI", "128K", "OpenAI 通用模型，适合推理与工具调用", 0xFF10A37F)
            lower.contains("gemini") -> m("Google", "1M", "Gemini 多模态模型，长上下文", 0xFF4285F4)
            lower.contains("claude") -> m("Anthropic", "200K", "Claude 模型，擅长长文与代码", 0xFFD97757)
            lower.contains("glm") -> m("智谱 AI", "128K", "GLM 系列模型，中文通用对话", 0xFF3859FF)
            lower.contains("doubao") -> m("豆包", "256K", "豆包大模型，通用对话与创作", 0xFF1664FF)
            lower.contains("kimi") || lower.contains("moonshot") -> m("Kimi", "256K", "Kimi 长上下文模型", 0xFF303030)
            lower.contains("grok") -> m("xAI", "128K", "Grok 通用模型", 0xFF202020)
            lower.contains("minimax") -> m("MiniMax", "1M", "MiniMax 多模态模型", 0xFFE95A5A)
            lower.contains("llama") -> m("Meta", "128K", "Llama 开源模型", 0xFF0866FF)
            else -> m(ownedBy.ifEmpty { "其他" }, "—", "通用模型 · 点击复制模型 ID", 0xFF6B7280)
        }
    }
}
