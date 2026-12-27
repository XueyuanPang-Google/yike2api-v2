package tool.yike2api.v2

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import com.materialkolor.PaletteStyle

enum class ThemeModeOption(val label: String) {
    System("跟随系统"), Light("浅色"), Dark("深色")
}

enum class PaletteOption(val label: String, val style: PaletteStyle) {
    TonalSpot("柔和", PaletteStyle.TonalSpot),
    Vibrant("鲜艳", PaletteStyle.Vibrant),
    Expressive("活泼", PaletteStyle.Expressive),
    Neutral("中性", PaletteStyle.Neutral),
    Rainbow("彩虹", PaletteStyle.Rainbow),
    FruitSalad("水果沙拉", PaletteStyle.FruitSalad),
    Monochrome("单色", PaletteStyle.Monochrome),
    Fidelity("原色", PaletteStyle.Fidelity),
    Content("内容", PaletteStyle.Content),
}

val SeedColors = listOf(
    Color(0xFF4A672D),
    Color(0xFF6750A4),
    Color(0xFF0061A4),
    Color(0xFF00695C),
    Color(0xFFB3261E),
    Color(0xFFB05A00),
    Color(0xFF7D5260),
    Color(0xFF5D4037),
    Color(0xFF37474F),
)

data class ThemeSettings(
    val mode: ThemeModeOption = ThemeModeOption.System,
    val palette: PaletteOption = PaletteOption.TonalSpot,
    val seedColor: Color = SeedColors.first(),
    val dynamicColor: Boolean = true,
    val amoled: Boolean = false,
)

class ThemeStore(context: Context) {
    private val prefs = context.getSharedPreferences("theme", Context.MODE_PRIVATE)

    var settings by mutableStateOf(load())
        private set

    private fun load(): ThemeSettings {
        val mode = runCatching { ThemeModeOption.valueOf(prefs.getString("mode", ThemeModeOption.System.name)!!) }
            .getOrDefault(ThemeModeOption.System)
        val palette = runCatching { PaletteOption.valueOf(prefs.getString("palette", PaletteOption.TonalSpot.name)!!) }
            .getOrDefault(PaletteOption.TonalSpot)
        val seed = Color(prefs.getInt("seed", SeedColors.first().toArgb()))
        return ThemeSettings(
            mode = mode,
            palette = palette,
            seedColor = seed,
            dynamicColor = prefs.getBoolean("dynamic", true),
            amoled = prefs.getBoolean("amoled", false),
        )
    }

    fun update(transform: (ThemeSettings) -> ThemeSettings) {
        val next = transform(settings)
        settings = next
        prefs.edit()
            .putString("mode", next.mode.name)
            .putString("palette", next.palette.name)
            .putInt("seed", next.seedColor.toArgb())
            .putBoolean("dynamic", next.dynamicColor)
            .putBoolean("amoled", next.amoled)
            .apply()
    }
}
