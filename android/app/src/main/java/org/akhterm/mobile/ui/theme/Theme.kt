package org.akhterm.mobile.ui.theme

import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import org.akhterm.mobile.data.model.ThemeMode

val LocalAkhTermColors = staticCompositionLocalOf { DarkAkhTermColors }

private val DarkColorScheme = darkColorScheme(
    primary = ZincDarkTextPrimary,
    onPrimary = ZincDarkBg,
    secondary = ZincDarkTextSecondary,
    onSecondary = ZincDarkBg,
    tertiary = AmberWaitingDark,
    background = ZincDarkBg,
    onBackground = ZincDarkTextPrimary,
    surface = ZincDarkSurface,
    onSurface = ZincDarkTextPrimary,
    surfaceVariant = ZincDarkSurfaceElevated,
    onSurfaceVariant = ZincDarkTextSecondary,
    outline = ZincDarkBorder,
    error = CrimsonErrorDark,
    onError = ZincDarkBg,
)

private val LightColorScheme = lightColorScheme(
    primary = ZincLightTextPrimary,
    onPrimary = Color.White,
    secondary = ZincLightTextSecondary,
    onSecondary = Color.White,
    tertiary = AmberWaitingLight,
    background = ZincLightBg,
    onBackground = ZincLightTextPrimary,
    surface = ZincLightSurface,
    onSurface = ZincLightTextPrimary,
    surfaceVariant = ZincLightSurfaceElevated,
    onSurfaceVariant = ZincLightTextSecondary,
    outline = ZincLightBorder,
    error = CrimsonErrorLight,
    onError = Color.White,
)

@Composable
fun AkhTermTheme(
    themeMode: ThemeMode,
    content: @Composable () -> Unit,
) {
    val darkTheme = when (themeMode) {
        ThemeMode.SYSTEM -> isSystemInDarkTheme()
        ThemeMode.DARK -> true
        ThemeMode.LIGHT -> false
    }
    val customColors = if (darkTheme) DarkAkhTermColors else LightAkhTermColors
    val materialColors = if (darkTheme) DarkColorScheme else LightColorScheme

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window ?: return@SideEffect
            val insetsController = WindowCompat.getInsetsController(window, view)
            insetsController.isAppearanceLightStatusBars = !darkTheme
            insetsController.isAppearanceLightNavigationBars = !darkTheme
        }
    }

    CompositionLocalProvider(LocalAkhTermColors provides customColors) {
        MaterialTheme(
            colorScheme = materialColors,
            typography = AkhTermTypography,
            content = content,
        )
    }
}
