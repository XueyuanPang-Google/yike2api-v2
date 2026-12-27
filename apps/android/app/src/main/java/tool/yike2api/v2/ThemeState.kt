package tool.yike2api.v2

import android.content.Context
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import com.materialkolor.PaletteStyle
import com.materialkolor.dynamiccolor.ColorSpec

enum class ThemeModeOption(val label: String) {
    System("跟随系统"), Light("浅色"), Dark("深色");

    companion object {
        /** System dark mode is only offered on Android 10+. */
        val supported: List<ThemeModeOption>
            get() = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) entries else entries.filter { it != System }
    }
}

enum class SpecOption(val label: String, val version: ColorSpec.SpecVersion) {
    Spec2021("Material 3 (2021)", ColorSpec.SpecVersion.SPEC_2021),
    Spec2025("Expressive (2025)", ColorSpec.SpecVersion.SPEC_2025),
    Spec2026("Spec 2026", ColorSpec.SpecVersion.SPEC_2026),
}

enum class ContrastOption(val label: String, val value: Double) {
    Reduced("柔和 -0.5", -0.5),
    Standard("标准 0", 0.0),
    High("增强 +0.5", 0.5),
    Maximum("高对比 +1.0", 1.0),
}

enum class PaletteOption(val label: String, val style: PaletteStyle, val supportedSpecs: List<SpecOption>) {
    TonalSpot("Tonal Spot", PaletteStyle.TonalSpot, listOf(SpecOption.Spec2021, SpecOption.Spec2025)),
    Neutral("Neutral", PaletteStyle.Neutral, listOf(SpecOption.Spec2021, SpecOption.Spec2025)),
    Vibrant("Vibrant", PaletteStyle.Vibrant, listOf(SpecOption.Spec2021, SpecOption.Spec2025)),
    Expressive("Expressive", PaletteStyle.Expressive, listOf(SpecOption.Spec2021, SpecOption.Spec2025)),
    Rainbow("Rainbow", PaletteStyle.Rainbow, listOf(SpecOption.Spec2021)),
    FruitSalad("FruitSalad", PaletteStyle.FruitSalad, listOf(SpecOption.Spec2021)),
    Monochrome("Monochrome", PaletteStyle.Monochrome, listOf(SpecOption.Spec2021)),
    Fidelity("Fidelity", PaletteStyle.Fidelity, listOf(SpecOption.Spec2021)),
    Content("Content", PaletteStyle.Content, listOf(SpecOption.Spec2021)),
    Cmf("CMF", PaletteStyle.Cmf(), listOf(SpecOption.Spec2026));

    fun effectiveSpec(preferred: SpecOption): SpecOption = preferred.takeIf { it in supportedSpecs } ?: supportedSpecs.last()
}

val SeedColors = listOf(
    Color(0xFF4A672D), Color(0xFF6750A4), Color(0xFF0061A4), Color(0xFF00695C),
    Color(0xFFB3261E), Color(0xFFB05A00), Color(0xFF7D5260), Color(0xFF5D4037),
    Color(0xFF37474F), Color(0xFF2E7D32), Color(0xFF00838F), Color(0xFF1565C0),
    Color(0xFF6A1B9A), Color(0xFFAD1457), Color(0xFFEF6C00), Color(0xFFF9A825),
)

data class ThemeSettings(
    val mode: ThemeModeOption = ThemeModeOption.System,
    val palette: PaletteOption = PaletteOption.TonalSpot,
    val colorSpec: SpecOption = SpecOption.Spec2025,
    val contrast: ContrastOption = ContrastOption.Standard,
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
        val spec = runCatching { SpecOption.valueOf(prefs.getString("color_spec", SpecOption.Spec2025.name)!!) }
            .getOrDefault(SpecOption.Spec2025)
        val contrast = runCatching { ContrastOption.valueOf(prefs.getString("contrast", ContrastOption.Standard.name)!!) }
            .getOrDefault(ContrastOption.Standard)
        val seed = Color(prefs.getInt("seed", SeedColors.first().toArgb()))
        return ThemeSettings(
            mode = mode,
            palette = palette,
            colorSpec = palette.effectiveSpec(spec),
            contrast = contrast,
            seedColor = seed,
            dynamicColor = prefs.getBoolean("dynamic", true),
            amoled = prefs.getBoolean("amoled", false),
        )
    }

    fun update(transform: (ThemeSettings) -> ThemeSettings) {
        var next = transform(settings)
        next = next.copy(colorSpec = next.palette.effectiveSpec(next.colorSpec))
        settings = next
        prefs.edit()
            .putString("mode", next.mode.name)
            .putString("palette", next.palette.name)
            .putString("color_spec", next.colorSpec.name)
            .putString("contrast", next.contrast.name)
            .putInt("seed", next.seedColor.toArgb())
            .putBoolean("dynamic", next.dynamicColor)
            .putBoolean("amoled", next.amoled)
            .apply()
    }
}
