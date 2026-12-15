package org.akhterm.mobile.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.SwitchColors
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextFieldColors
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.akhterm.mobile.ui.theme.LocalAkhTermColors

@Composable
fun Modifier.tactileSurface(
    shape: Shape,
    backgroundColor: Color,
    borderColor: Color? = null,
    borderWidth: Dp = 1.dp,
    enabled: Boolean = true,
    role: Role = Role.Button,
    onClick: () -> Unit,
): Modifier {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed && enabled) 0.97f else 1f,
        animationSpec = tween(durationMillis = 140, easing = FastOutSlowInEasing),
        label = "tactile_scale",
    )
    return this
        .graphicsLayer {
            scaleX = scale
            scaleY = scale
        }
        .clip(shape)
        .background(backgroundColor)
        .then(
            if (borderColor != null) {
                Modifier.border(borderWidth, borderColor, shape)
            } else {
                Modifier
            },
        )
        .clickable(
            enabled = enabled,
            role = role,
            interactionSource = interactionSource,
            indication = ripple(),
            onClick = onClick,
        )
}

@Composable
fun TopBarActionButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    active: Boolean = false,
    tint: Color? = null,
) {
    val colors = LocalAkhTermColors.current
    val bg by animateColorAsState(
        targetValue = if (active) colors.surfaceElevated else Color.Transparent,
        animationSpec = tween(durationMillis = 160, easing = FastOutSlowInEasing),
        label = "topbar_btn_bg",
    )
    val iconTint = tint ?: if (active) colors.textPrimary else colors.textSecondary

    Box(
        modifier = modifier
            .size(38.dp)
            .tactileSurface(shape = CircleShape, backgroundColor = bg, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = iconTint,
            modifier = Modifier.size(20.dp),
        )
    }
}

@Composable
fun ZincPrimaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    loading: Boolean = false,
    icon: ImageVector? = null,
    containerColor: Color? = null,
    contentColor: Color? = null,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(10.dp)
    val bg = containerColor ?: colors.textPrimary
    val fg = contentColor ?: colors.background
    val effectiveBg = if (enabled) bg else colors.surfaceElevated
    val effectiveFg = if (enabled) fg else colors.textMuted

    Row(
        modifier = modifier
            .height(42.dp)
            .tactileSurface(
                shape = shape,
                backgroundColor = effectiveBg,
                enabled = enabled && !loading,
                onClick = onClick,
            )
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
    ) {
        if (loading) {
            CircularProgressIndicator(
                modifier = Modifier.size(16.dp),
                strokeWidth = 2.dp,
                color = effectiveFg,
            )
        } else {
            if (icon != null) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = effectiveFg,
                    modifier = Modifier.size(17.dp),
                )
            }
            Text(
                text = text,
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold),
                color = effectiveFg,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
fun ZincSecondaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    loading: Boolean = false,
    icon: ImageVector? = null,
    containerColor: Color? = null,
    borderColor: Color? = null,
    contentColor: Color? = null,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(10.dp)
    val bg = containerColor ?: colors.surfaceElevated
    val fg = if (enabled) (contentColor ?: colors.textPrimary) else colors.textMuted

    Row(
        modifier = modifier
            .height(42.dp)
            .tactileSurface(
                shape = shape,
                backgroundColor = bg,
                borderColor = borderColor ?: colors.border,
                enabled = enabled && !loading,
                onClick = onClick,
            )
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
    ) {
        if (loading) {
            CircularProgressIndicator(
                modifier = Modifier.size(16.dp),
                strokeWidth = 2.dp,
                color = fg,
            )
        } else {
            if (icon != null) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = fg,
                    modifier = Modifier.size(17.dp),
                )
            }
            Text(
                text = text,
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                color = fg,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
fun ZincCompactActionButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    icon: ImageVector? = null,
    containerColor: Color? = null,
    borderColor: Color? = null,
    contentColor: Color? = null,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(8.dp)
    val bg = if (enabled) (containerColor ?: colors.surfaceElevated) else colors.surface
    val fg = if (enabled) (contentColor ?: colors.textPrimary) else colors.textMuted
    val effectiveBorder = borderColor?.let { if (enabled) it else colors.border }

    Row(
        modifier = modifier
            .height(36.dp)
            .tactileSurface(
                shape = shape,
                backgroundColor = bg,
                borderColor = effectiveBorder,
                enabled = enabled,
                onClick = onClick,
            )
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally),
    ) {
        if (icon != null) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = fg,
                modifier = Modifier.size(16.dp),
            )
        }
        Text(
            text = text,
            style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
            color = fg,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun ZincSegmentedTabs(
    labels: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
    icons: List<ImageVector?> = emptyList(),
) {
    val colors = LocalAkhTermColors.current
    val outerShape = RoundedCornerShape(10.dp)
    val innerShape = RoundedCornerShape(7.dp)

    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(outerShape)
            .background(if (colors.isDark) Color(0xFF101014) else colors.surfaceElevated)
            .border(1.dp, colors.border, outerShape)
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        labels.forEachIndexed { index, label ->
            val selected = index == selectedIndex
            val icon = icons.getOrNull(index)
            val thumbBg by animateColorAsState(
                targetValue = if (selected) {
                    if (colors.isDark) Color(0xFF24242B) else Color.White
                } else {
                    Color.Transparent
                },
                animationSpec = tween(durationMillis = 160, easing = FastOutSlowInEasing),
                label = "seg_thumb_$index",
            )
            Row(
                modifier = Modifier
                    .weight(1f)
                    .height(34.dp)
                    .tactileSurface(
                        shape = innerShape,
                        backgroundColor = thumbBg,
                        onClick = { onSelect(index) },
                    )
                    .padding(horizontal = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
            ) {
                if (icon != null) {
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = if (selected) colors.textPrimary else colors.textMuted,
                        modifier = Modifier.size(16.dp),
                    )
                }
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelMedium.copy(
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                    ),
                    color = if (selected) colors.textPrimary else colors.textSecondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
fun zincTextFieldColors(): TextFieldColors {
    val colors = LocalAkhTermColors.current
    return OutlinedTextFieldDefaults.colors(
        focusedBorderColor = colors.borderStrong,
        unfocusedBorderColor = colors.border,
        focusedContainerColor = colors.inputBg,
        unfocusedContainerColor = colors.inputBg,
        cursorColor = colors.textPrimary,
        focusedLabelColor = colors.textSecondary,
        unfocusedLabelColor = colors.textMuted,
        focusedTextColor = colors.textPrimary,
        unfocusedTextColor = colors.textPrimary,
        focusedPlaceholderColor = colors.textMuted,
        unfocusedPlaceholderColor = colors.textMuted,
    )
}

@Composable
fun zincSwitchColors(): SwitchColors {
    val colors = LocalAkhTermColors.current
    return SwitchDefaults.colors(
        checkedThumbColor = colors.background,
        checkedTrackColor = colors.textPrimary,
        checkedBorderColor = colors.textPrimary,
        uncheckedThumbColor = colors.textMuted,
        uncheckedTrackColor = colors.surfaceElevated,
        uncheckedBorderColor = colors.border,
    )
}
