package org.akhterm.mobile.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.akhterm.mobile.R
import org.akhterm.mobile.data.model.ConnectionState
import org.akhterm.mobile.data.model.PaneState
import org.akhterm.mobile.ui.theme.LocalAkhTermColors

@Composable
fun ConnectionStatusInline(
    state: ConnectionState,
    hostName: String?,
    modifier: Modifier = Modifier,
) {
    val colors = LocalAkhTermColors.current
    val (dotColor, labelRes) = when (state) {
        ConnectionState.CONNECTED -> colors.done to R.string.status_connected
        ConnectionState.CONNECTING -> colors.working to R.string.status_connecting
        ConnectionState.RECONNECTING -> colors.waiting to R.string.status_reconnecting
        ConnectionState.UNAUTHORIZED -> colors.error to R.string.status_unauthorized
        ConnectionState.ERROR -> colors.error to R.string.status_error
        ConnectionState.DISCONNECTED -> colors.textMuted to R.string.status_disconnected
    }

    val label = if (state == ConnectionState.CONNECTED && !hostName.isNullOrBlank()) {
        hostName
    } else {
        stringResource(labelRes)
    }

    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .size(7.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Text(
            text = label,
            style = MaterialTheme.typography.bodySmall,
            color = if (state == ConnectionState.CONNECTED) colors.textSecondary else dotColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun paneStateColor(state: PaneState): Color {
    val colors = LocalAkhTermColors.current
    return when (state) {
        PaneState.WAITING -> colors.waiting
        PaneState.WORKING -> colors.working
        PaneState.DONE -> colors.done
        PaneState.ERROR -> colors.error
        PaneState.IDLE -> colors.textMuted
    }
}

fun paneStateLabelRes(state: PaneState): Int = when (state) {
    PaneState.WAITING -> R.string.state_waiting
    PaneState.WORKING -> R.string.state_working
    PaneState.DONE -> R.string.state_done
    PaneState.ERROR -> R.string.state_error
    PaneState.IDLE -> R.string.state_idle
}

@Composable
fun PaneStateInline(
    agent: String?,
    state: PaneState,
    unread: Boolean = false,
    modifier: Modifier = Modifier,
) {
    val colors = LocalAkhTermColors.current
    val stateColor = paneStateColor(state)
    val stateText = stringResource(paneStateLabelRes(state))

    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .size(7.dp)
                .clip(CircleShape)
                .background(stateColor),
        )
        if (!agent.isNullOrBlank()) {
            Text(
                text = agent,
                style = MaterialTheme.typography.labelMedium.copy(
                    fontWeight = if (unread) FontWeight.Bold else FontWeight.SemiBold,
                ),
                color = colors.textPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = "·",
                style = MaterialTheme.typography.labelMedium,
                color = colors.textMuted,
            )
        }
        Text(
            text = stateText,
            style = MaterialTheme.typography.labelMedium,
            color = if (state == PaneState.IDLE) colors.textMuted else stateColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

fun formatElapsed(seconds: Long?): String? {
    if (seconds == null || seconds < 0) return null
    return when {
        seconds < 60 -> "${seconds}s"
        seconds < 3600 -> {
            val mins = seconds / 60
            val secs = seconds % 60
            "${mins}m ${secs.toString().padStart(2, '0')}s"
        }

        else -> {
            val hours = seconds / 3600
            val mins = (seconds % 3600) / 60
            "${hours}h ${mins.toString().padStart(2, '0')}m"
        }
    }
}

fun formatLastActivity(
    lastActivityUnix: Long?,
    nowSecs: Long = System.currentTimeMillis() / 1000L,
    justNowLabel: String = "now",
): String? {
    if (lastActivityUnix == null || lastActivityUnix <= 0L) return null
    val delta = (nowSecs - lastActivityUnix).coerceAtLeast(0L)
    return when {
        delta < 45L -> justNowLabel
        delta < 3600L -> "${delta / 60L}m"
        delta < 86_400L -> "${delta / 3600L}h"
        else -> "${delta / 86_400L}d"
    }
}
