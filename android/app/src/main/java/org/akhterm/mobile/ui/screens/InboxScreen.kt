package org.akhterm.mobile.ui.screens

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.NotificationsActive
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import kotlinx.coroutines.launch
import org.akhterm.mobile.R
import org.akhterm.mobile.data.model.ApprovalAction
import org.akhterm.mobile.data.model.ConnectionState
import org.akhterm.mobile.data.model.PaneState
import org.akhterm.mobile.data.model.RemotePaneSummary
import org.akhterm.mobile.data.repository.RemoteRepository
import org.akhterm.mobile.domain.InboxGrouping
import org.akhterm.mobile.domain.InboxSectionKind
import org.akhterm.mobile.domain.TerminalDisplayItem
import org.akhterm.mobile.domain.TerminalLineFormatter
import org.akhterm.mobile.ui.components.ConnectionStatusInline
import org.akhterm.mobile.ui.components.PaneStateInline
import org.akhterm.mobile.ui.components.TopBarActionButton
import org.akhterm.mobile.ui.components.ZincCompactActionButton
import org.akhterm.mobile.ui.components.ZincPrimaryButton
import org.akhterm.mobile.ui.components.formatElapsed
import org.akhterm.mobile.ui.theme.LocalAkhTermColors
import org.akhterm.mobile.ui.theme.TerminalMonoStyle

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InboxScreen(
    repository: RemoteRepository,
    onOpenPane: (String) -> Unit,
    onOpenSettings: () -> Unit,
    onRepairNeeded: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalAkhTermColors.current
    val scope = rememberCoroutineScope()
    val snackbarHostState = remember { SnackbarHostState() }

    val credentials by repository.credentials.collectAsState()
    val connectionState by repository.connectionState.collectAsState()
    val status by repository.status.collectAsState()
    val lastError by repository.lastError.collectAsState()

    var isRefreshing by remember { mutableStateOf(false) }
    var busyPaneId by remember { mutableStateOf<String?>(null) }

    var hasNotificationPermission by remember {
        mutableStateOf(
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                ContextCompat.checkSelfPermission(
                    context,
                    Manifest.permission.POST_NOTIFICATIONS,
                ) == PackageManager.PERMISSION_GRANTED
            } else {
                true
            },
        )
    }
    val notificationPermLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { granted ->
        hasNotificationPermission = granted
    }

    val sections = remember(status) {
        InboxGrouping.groupPanes(status?.panes.orEmpty())
    }

    fun triggerRefresh() {
        scope.launch {
            isRefreshing = true
            repository.refreshStatus().onFailure { err ->
                err.message?.let { snackbarHostState.showSnackbar(it) }
            }
            isRefreshing = false
        }
    }

    fun quickApprove(paneId: String, action: ApprovalAction) {
        scope.launch {
            busyPaneId = paneId
            repository.approve(paneId, action).onFailure { err ->
                err.message?.let { snackbarHostState.showSnackbar(it) }
            }
            busyPaneId = null
        }
    }

    Scaffold(
        containerColor = colors.background,
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(colors.background)
                    .statusBarsPadding(),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(
                        modifier = Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(
                            text = stringResource(R.string.inbox_title),
                            style = MaterialTheme.typography.titleLarge,
                            color = colors.textPrimary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        ConnectionStatusInline(
                            state = connectionState,
                            hostName = status?.hostName ?: credentials?.hostName,
                        )
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        TopBarActionButton(
                            icon = Icons.Rounded.Refresh,
                            contentDescription = stringResource(R.string.inbox_refresh),
                            onClick = { triggerRefresh() },
                        )
                        TopBarActionButton(
                            icon = Icons.Rounded.Settings,
                            contentDescription = stringResource(R.string.inbox_settings),
                            onClick = onOpenSettings,
                        )
                    }
                }
                HorizontalDivider(thickness = 1.dp, color = colors.border)
            }
        },
    ) { padding ->
        PullToRefreshBox(
            isRefreshing = isRefreshing,
            onRefresh = { triggerRefresh() },
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !hasNotificationPermission) {
                    item(key = "notif_banner") {
                        NoticeStrip(
                            accent = colors.waiting,
                            icon = Icons.Rounded.NotificationsActive,
                            message = stringResource(R.string.inbox_notifications_banner),
                            actionLabel = stringResource(R.string.inbox_notifications_enable),
                            onAction = {
                                notificationPermLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                            },
                        )
                    }
                }

                if (connectionState == ConnectionState.UNAUTHORIZED) {
                    item(key = "unauthorized_card") {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(12.dp))
                                .background(colors.surface)
                                .border(1.dp, colors.error.copy(alpha = 0.45f), RoundedCornerShape(12.dp))
                                .padding(16.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Text(
                                text = stringResource(R.string.inbox_unauthorized_title),
                                style = MaterialTheme.typography.titleMedium,
                                color = colors.error,
                            )
                            Text(
                                text = stringResource(R.string.inbox_unauthorized_body),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.textSecondary,
                            )
                            ZincPrimaryButton(
                                text = stringResource(R.string.inbox_repair_button),
                                onClick = onRepairNeeded,
                                containerColor = colors.error,
                                contentColor = Color.White,
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                } else if (!lastError.isNullOrBlank() && connectionState != ConnectionState.CONNECTED) {
                    item(key = "error_banner") {
                        NoticeStrip(
                            accent = colors.error,
                            icon = null,
                            message = lastError.orEmpty(),
                            actionLabel = stringResource(R.string.inbox_retry_button),
                            onAction = { triggerRefresh() },
                        )
                    }
                }

                if (sections.isEmpty()) {
                    item(key = "empty_state") {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(top = 48.dp, start = 16.dp, end = 16.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(44.dp)
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(colors.surfaceElevated)
                                    .border(1.dp, colors.border, RoundedCornerShape(12.dp)),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.Terminal,
                                    contentDescription = null,
                                    tint = colors.textSecondary,
                                    modifier = Modifier.size(22.dp),
                                )
                            }
                            Text(
                                text = stringResource(R.string.inbox_empty_title),
                                style = MaterialTheme.typography.titleMedium,
                                color = colors.textPrimary,
                            )
                            Text(
                                text = stringResource(R.string.inbox_empty_body),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.textSecondary,
                            )
                        }
                    }
                } else {
                    sections.forEach { section ->
                        item(key = "section_${section.kind.name}") {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                SectionHeader(
                                    kind = section.kind,
                                    count = section.panes.size,
                                )
                                val groupShape = RoundedCornerShape(12.dp)
                                Column(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clip(groupShape)
                                        .background(colors.surface)
                                        .border(1.dp, colors.border, groupShape),
                                ) {
                                    section.panes.forEachIndexed { index, pane ->
                                        PaneRow(
                                            pane = pane,
                                            isBusy = busyPaneId == pane.paneId,
                                            onClick = { onOpenPane(pane.paneId) },
                                            onQuickApprove = { quickApprove(pane.paneId, ApprovalAction.YES) },
                                            onQuickReject = { quickApprove(pane.paneId, ApprovalAction.NO) },
                                        )
                                        if (index < section.panes.lastIndex) {
                                            HorizontalDivider(
                                                thickness = 1.dp,
                                                color = colors.border,
                                                modifier = Modifier.padding(horizontal = 16.dp),
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                item(key = "bottom_spacer") {
                    Spacer(Modifier.height(16.dp))
                }
            }
        }
    }
}

@Composable
private fun NoticeStrip(
    accent: Color,
    icon: androidx.compose.ui.graphics.vector.ImageVector?,
    message: String,
    actionLabel: String,
    onAction: () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(10.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .clip(shape)
            .background(colors.surface)
            .border(1.dp, colors.border, shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .width(3.dp)
                .fillMaxHeight()
                .background(accent),
        )
        Row(
            modifier = Modifier
                .weight(1f)
                .padding(start = 12.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (icon != null) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = accent,
                    modifier = Modifier.size(18.dp),
                )
            }
            Text(
                text = message,
                style = MaterialTheme.typography.bodySmall,
                color = colors.textPrimary,
                modifier = Modifier.weight(1f),
            )
            ZincCompactActionButton(
                text = actionLabel,
                onClick = onAction,
                containerColor = colors.surfaceElevated,
                borderColor = colors.border,
                contentColor = colors.textPrimary,
            )
        }
    }
}

@Composable
private fun SectionHeader(
    kind: InboxSectionKind,
    count: Int,
) {
    val colors = LocalAkhTermColors.current
    val (labelRes, titleColor) = when (kind) {
        InboxSectionKind.NEEDS_APPROVAL -> R.string.section_needs_approval to colors.waiting
        InboxSectionKind.ERROR -> R.string.section_error to colors.error
        InboxSectionKind.WORKING -> R.string.section_working to colors.textSecondary
        InboxSectionKind.DONE -> R.string.section_done to colors.textSecondary
        InboxSectionKind.IDLE -> R.string.section_idle to colors.textMuted
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = stringResource(labelRes),
            style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
            color = titleColor,
        )
        Text(
            text = count.toString(),
            style = MaterialTheme.typography.labelMedium,
            color = colors.textMuted,
        )
    }
}

@Composable
private fun PaneRow(
    pane: RemotePaneSummary,
    isBusy: Boolean,
    onClick: () -> Unit,
    onQuickApprove: () -> Unit,
    onQuickReject: () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val edgeAccent: Color? = when (pane.state) {
        PaneState.WAITING -> colors.waiting
        PaneState.ERROR -> colors.error
        else -> null
    }
    val worktreeLabel = stringResource(R.string.worktree_badge)
    val previewLines = remember(pane.previewLines) {
        TerminalLineFormatter.formatLines(pane.previewLines, wrapMode = true)
            .filterIsInstance<TerminalDisplayItem.TextLine>()
            .filter { it.text.isNotBlank() }
            .takeLast(2)
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .clickable(onClick = onClick),
    ) {
        if (edgeAccent != null) {
            Box(
                modifier = Modifier
                    .width(3.dp)
                    .fillMaxHeight()
                    .background(edgeAccent),
            )
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            // Line 1: Agent + semantic state on left, tabular elapsed + chevron on right
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                PaneStateInline(
                    agent = pane.agent,
                    state = pane.state,
                    unread = pane.unread,
                    modifier = Modifier.weight(1f),
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    formatElapsed(pane.elapsedSecs)?.let { elapsed ->
                        Text(
                            text = elapsed,
                            style = MaterialTheme.typography.labelMedium,
                            color = colors.textMuted,
                        )
                    }
                    Icon(
                        imageVector = Icons.Rounded.ChevronRight,
                        contentDescription = null,
                        tint = colors.textMuted,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }

            // Line 2: Tab title
            Text(
                text = pane.tabTitle,
                style = MaterialTheme.typography.titleMedium,
                color = colors.textPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )

            // Line 3: Calm inline typographic metadata (zero bordered badge soup)
            val metaText = remember(
                pane.repoName,
                pane.branchBadge,
                pane.isWorktree,
                pane.sshHost,
                pane.contextBadge,
                colors,
                worktreeLabel,
            ) {
                buildAnnotatedString {
                    var count = 0
                    fun appendPart(text: String, color: Color = colors.textSecondary) {
                        if (text.isBlank()) return
                        if (count > 0) {
                            withStyle(SpanStyle(color = colors.textMuted)) { append("  ·  ") }
                        }
                        withStyle(SpanStyle(color = color)) { append(text) }
                        count++
                    }
                    appendPart(pane.repoName)
                    appendPart(
                        pane.branchBadge,
                        color = if (pane.isWorktree) colors.accent else colors.textSecondary,
                    )
                    if (pane.isWorktree) {
                        appendPart(worktreeLabel, color = colors.accent)
                    }
                    pane.sshHost?.takeIf { it.isNotBlank() }?.let { host ->
                        appendPart("ssh:$host", color = colors.working)
                    }
                    pane.contextBadge?.takeIf { it.isNotBlank() }?.let { ctx ->
                        appendPart(ctx, color = colors.textMuted)
                    }
                }
            }
            if (metaText.isNotEmpty()) {
                Text(
                    text = metaText,
                    style = MaterialTheme.typography.bodySmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            // Line 4: Clean terminal output preview (box-drawing rules stripped)
            if (previewLines.isNotEmpty()) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 2.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(colors.terminalBackground)
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    previewLines.forEach { item ->
                        Text(
                            text = item.text,
                            style = TerminalMonoStyle,
                            color = colors.terminalText,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }

            // Line 5: Focused approval action bar when waiting
            if (pane.state == PaneState.WAITING) {
                if (!pane.approvalSnippet.isNullOrBlank()) {
                    Text(
                        text = pane.approvalSnippet,
                        style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.Medium),
                        color = colors.waiting,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(top = 2.dp),
                    )
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    ZincCompactActionButton(
                        text = stringResource(R.string.action_approve),
                        onClick = onQuickApprove,
                        enabled = !isBusy,
                        icon = Icons.Rounded.Check,
                        containerColor = colors.waiting,
                        contentColor = Color(0xFF0A0A0C),
                        modifier = Modifier.weight(1f),
                    )
                    ZincCompactActionButton(
                        text = stringResource(R.string.action_no),
                        onClick = onQuickReject,
                        enabled = !isBusy,
                        icon = Icons.Rounded.Close,
                        containerColor = Color.Transparent,
                        borderColor = colors.border,
                        contentColor = colors.textSecondary,
                    )
                }
            }
        }
    }
}
