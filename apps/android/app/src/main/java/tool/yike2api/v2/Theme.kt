package tool.yike2api.v2

import android.app.Activity
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Typography
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.core.view.WindowCompat
import com.materialkolor.material3.dynamicColorScheme

@Composable
private fun rememberAppFontFamily(): FontFamily = remember {
    // Google Sans Flex for Latin/digits; missing CJK glyphs fall back to system Noto Sans CJK/SC.
    FontFamily(
        Font(R.font.google_sans_flex_regular, weight = FontWeight.Normal),
        Font(R.font.google_sans_flex_medium, weight = FontWeight.Medium),
        Font(R.font.google_sans_flex_semibold, weight = FontWeight.SemiBold),
        Font(R.font.google_sans_flex_bold, weight = FontWeight.Bold),
    )
}

private fun Typography.withAppFont(family: FontFamily): Typography = Typography(
    displayLarge = displayLarge.copy(fontFamily = family),
    displayMedium = displayMedium.copy(fontFamily = family),
    displaySmall = displaySmall.copy(fontFamily = family),
    headlineLarge = headlineLarge.copy(fontFamily = family),
    headlineMedium = headlineMedium.copy(fontFamily = family),
    headlineSmall = headlineSmall.copy(fontFamily = family),
    titleLarge = titleLarge.copy(fontFamily = family),
    titleMedium = titleMedium.copy(fontFamily = family),
    titleSmall = titleSmall.copy(fontFamily = family),
    bodyLarge = bodyLarge.copy(fontFamily = family),
    bodyMedium = bodyMedium.copy(fontFamily = family),
    bodySmall = bodySmall.copy(fontFamily = family),
    labelLarge = labelLarge.copy(fontFamily = family),
    labelMedium = labelMedium.copy(fontFamily = family),
    labelSmall = labelSmall.copy(fontFamily = family),
)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun YikeTheme(store: ThemeStore, content: @Composable () -> Unit) {
    val settings = store.settings
    val systemDark = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && isSystemInDarkTheme()
    val dark = when (settings.mode) {
        ThemeModeOption.System -> systemDark
        ThemeModeOption.Light -> false
        ThemeModeOption.Dark -> true
    }
    val context = LocalContext.current
    val base: ColorScheme = if (settings.dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
    } else {
        dynamicColorScheme(
            seedColor = settings.seedColor,
            isDark = dark,
            style = settings.palette.style,
            contrastLevel = settings.contrast.value,
            specVersion = settings.palette.effectiveSpec(settings.colorSpec).version,
        )
    }
    val scheme = if (settings.amoled && dark) {
        base.copy(
            background = Color.Black,
            surface = Color.Black,
            surfaceDim = Color.Black,
            surfaceBright = Color(0xFF0B0B0B),
            surfaceContainerLowest = Color.Black,
            surfaceContainerLow = Color.Black,
            surfaceContainer = Color.Black,
            surfaceContainerHigh = Color.Black,
            surfaceContainerHighest = Color(0xFF101010),
        )
    } else base

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !dark
                isAppearanceLightNavigationBars = !dark
            }
        }
    }

    MaterialExpressiveTheme(
        colorScheme = scheme,
        motionScheme = MotionScheme.expressive(),
        typography = Typography().withAppFont(rememberAppFontFamily()),
        content = content,
    )
}
