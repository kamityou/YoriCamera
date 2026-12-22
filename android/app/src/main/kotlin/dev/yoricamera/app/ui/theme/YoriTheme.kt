package dev.yoricamera.app.ui.theme

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * Design tokens strictly adapted from DESIGN.md §2, §3, and §10 (Tesla-inspired restraint).
 * - Single chromatic accent: Electric Blue (#3E6AE1)
 * - Translucent Carbon Dark floating surfaces over full-bleed live preview
 * - Zero drop shadows, zero gradients, zero decorative borders
 * - 4.dp sharp corner radii on interactive controls; 12.dp on outer floating HUD container
 * - Weights strictly 400 (Normal) and 500 (Medium), tabular numerals ("tnum") for numbers
 */
object YoriColors {
    val ElectricBlue = Color(0xFF3E6AE1)
    val CarbonDarkSolid = Color(0xFF171A20)
    val CarbonDarkSurface = Color(0xB8171A20) // ~72% alpha translucent overlay
    val CarbonDarkSubtle = Color(0x8C171A20)
    val PureWhite = Color(0xFFFFFFFF)
    val PaleSilver = Color(0xFFD0D1D2)
    val SilverFog = Color(0xFF8E8E8E)
    val SegmentIdle = Color(0x1EFFFFFF)
    val SegmentDisabled = Color(0x0DFFFFFF)
    val HairlineDivider = Color(0x24FFFFFF)
}

object YoriShapes {
    val Control = RoundedCornerShape(4.dp)
    val HudContainer = RoundedCornerShape(12.dp)
    val StatusBadge = RoundedCornerShape(4.dp)
}

object YoriMotion {
    // Tesla 0.33s signature curve from DESIGN.md §10.2
    const val HUD_ENTER_MS = 330
    val HudEnterEasing = CubicBezierEasing(0.5f, 0f, 0f, 0.75f)

    // Exit slightly faster than enter with crisp ease-out (emil-design-eng / animate)
    const val HUD_EXIT_MS = 220
    val HudExitEasing = CubicBezierEasing(0.23f, 1f, 0.32f, 1f)

    // Responsive button press feedback (scale 0.97)
    const val PRESS_MS = 140
    val PressEasing = CubicBezierEasing(0.23f, 1f, 0.32f, 1f)

    const val COLOR_TRANSITION_MS = 200
}

object YoriTextStyles {
    val ControlLabel = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 14.sp,
        lineHeight = 17.sp,
        fontFeatureSettings = "tnum",
    )

    val SectionCaption = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 11.sp,
        lineHeight = 14.sp,
    )

    val StatusPrimary = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 13.sp,
        lineHeight = 16.sp,
    )

    val TelemetryNumeric = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 13.sp,
        lineHeight = 16.sp,
        fontFeatureSettings = "tnum",
    )

    val PermissionTitle = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 24.sp,
        lineHeight = 30.sp,
    )

    val PermissionBody = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    )
}

private val YoriDarkScheme = darkColorScheme(
    primary = YoriColors.ElectricBlue,
    onPrimary = YoriColors.PureWhite,
    background = YoriColors.CarbonDarkSolid,
    onBackground = YoriColors.PureWhite,
    surface = YoriColors.CarbonDarkSolid,
    onSurface = YoriColors.PureWhite,
)

private val YoriMaterialTypography = Typography(
    bodyMedium = YoriTextStyles.PermissionBody,
    labelLarge = YoriTextStyles.ControlLabel,
)

@Composable
fun YoriCameraTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = YoriDarkScheme,
        typography = YoriMaterialTypography,
        content = content,
    )
}
