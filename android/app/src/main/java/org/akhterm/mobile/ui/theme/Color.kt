package org.akhterm.mobile.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

// Obsidian Zinc dark surface system matching AkhTerm Desktop
val ZincDarkBg = Color(0xFF0A0A0C)
val ZincDarkSurface = Color(0xFF121215)
val ZincDarkSurfaceElevated = Color(0xFF1B1B20)
val ZincDarkTerminalBg = Color(0xFF0D0D10)
val ZincDarkInputBg = Color(0xFF141418)
val ZincDarkBorder = Color(0xFF222228)
val ZincDarkBorderStrong = Color(0xFF4A4A55)
val ZincDarkTextPrimary = Color(0xFFF5F5F7)
val ZincDarkTextSecondary = Color(0xFFA1A1AA)
val ZincDarkTextMuted = Color(0xFF7E7E88)

// Gallery Stone light surface system
val ZincLightBg = Color(0xFFF7F7F8)
val ZincLightSurface = Color(0xFFFFFFFF)
val ZincLightSurfaceElevated = Color(0xFFEFEFF2)
val ZincLightTerminalBg = Color(0xFF111114)
val ZincLightInputBg = Color(0xFFF3F3F6)
val ZincLightBorder = Color(0xFFE4E4E9)
val ZincLightBorderStrong = Color(0xFFA1A1AE)
val ZincLightTextPrimary = Color(0xFF0C0C0E)
val ZincLightTextSecondary = Color(0xFF4E4E57)
val ZincLightTextMuted = Color(0xFF6B6B76)

// Purposeful semantic state hues (reserved strictly for live status & approvals)
val AmberWaitingDark = Color(0xFFE5A00D)
val CobaltWorkingDark = Color(0xFF60A5FA)
val EmeraldDoneDark = Color(0xFF34D399)
val CrimsonErrorDark = Color(0xFFF87171)
val IndigoAccentDark = Color(0xFFA78BFA)

val AmberWaitingLight = Color(0xFFB45309)
val CobaltWorkingLight = Color(0xFF1D4ED8)
val EmeraldDoneLight = Color(0xFF15803D)
val CrimsonErrorLight = Color(0xFFB91C1C)
val IndigoAccentLight = Color(0xFF6D28D9)

@Immutable
data class AkhTermColors(
    val background: Color,
    val surface: Color,
    val surfaceElevated: Color,
    val terminalBackground: Color,
    val terminalText: Color,
    val terminalDivider: Color,
    val inputBg: Color,
    val border: Color,
    val borderStrong: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textMuted: Color,
    val waiting: Color,
    val working: Color,
    val done: Color,
    val error: Color,
    val accent: Color,
    val isDark: Boolean,
)

val DarkAkhTermColors = AkhTermColors(
    background = ZincDarkBg,
    surface = ZincDarkSurface,
    surfaceElevated = ZincDarkSurfaceElevated,
    terminalBackground = ZincDarkTerminalBg,
    terminalText = Color(0xFFE4E4EA),
    terminalDivider = Color(0xFF23232A),
    inputBg = ZincDarkInputBg,
    border = ZincDarkBorder,
    borderStrong = ZincDarkBorderStrong,
    textPrimary = ZincDarkTextPrimary,
    textSecondary = ZincDarkTextSecondary,
    textMuted = ZincDarkTextMuted,
    waiting = AmberWaitingDark,
    working = CobaltWorkingDark,
    done = EmeraldDoneDark,
    error = CrimsonErrorDark,
    accent = IndigoAccentDark,
    isDark = true,
)

val LightAkhTermColors = AkhTermColors(
    background = ZincLightBg,
    surface = ZincLightSurface,
    surfaceElevated = ZincLightSurfaceElevated,
    terminalBackground = ZincLightTerminalBg,
    terminalText = Color(0xFFECECF0),
    terminalDivider = Color(0xFF2A2A32),
    inputBg = ZincLightInputBg,
    border = ZincLightBorder,
    borderStrong = ZincLightBorderStrong,
    textPrimary = ZincLightTextPrimary,
    textSecondary = ZincLightTextSecondary,
    textMuted = ZincLightTextMuted,
    waiting = AmberWaitingLight,
    working = CobaltWorkingLight,
    done = EmeraldDoneLight,
    error = CrimsonErrorLight,
    accent = IndigoAccentLight,
    isDark = false,
)
