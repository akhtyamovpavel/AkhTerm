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
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.NotificationsActive
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.akhterm.mobile.R
import org.akhterm.mobile.data.model.ApprovalAction
import org.akhterm.mobile.data.model.ConnectionState
import org.akhterm.mobile.data.model.PaneState
import org.akhterm.mobile.data.model.RemotePaneSummary
import org.akhterm.mobile.data.repository.RemoteRepository
import org.akhterm.mobile.domain.InboxGrouping
import org.akhterm.mobile.domain.InboxSectionKind
import org.akhterm.mobile.domain.InboxSortMode
import org.akhterm.mobile.domain.TerminalDisplayItem
import org.akhterm.mobile.domain.TerminalLineFormatter
import org.akhterm.mobile.ui.components.ConnectionStatusInline
import org.akhterm.mobile.ui.components.PaneStateInline
import org.akhterm.mobile.ui.components.TopBarActionButton
import org.akhterm.mobile.ui.components.ZincCompactActionButton
import org.akhterm.mobile.ui.components.ZincPrimaryButton
import org.akhterm.mobile.ui.components.ZincSecondaryButton
import org.akhterm.mobile.ui.components.ZincSegmentedTabs
import org.akhterm.mobile.ui.components.formatElapsed
import org.akhterm.mobile.ui.components.formatLastActivity
import org.akhterm.mobile.ui.theme.LocalAkhTermColors
import org.akhterm.mobile.ui.theme.TerminalMonoStyle

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InboxScreen(
    repository: RemoteRepository,
    backgroundMonitorEnabled: Boolean = true,
    onOpenPane: (String) -> Unit,
    onOpenSettings: () -> Unit,
    onRepairNeeded: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val colors = LocalAkhTermColors.current
    val scope = rememberCoroutineScope()
    val snackbarHostState = remember { SnackbarHostState() }

    val credentials by repository.credentials.collectAsState()
    val connectionState by repository.connectionState.collectAsState()
    val status by repository.status.collectAsState()
    val lastError by repository.lastError.collectAsState()

    var isRefreshing by remember { mutableStateOf(false) }
    var busyPaneIds by remember { mutableStateOf<Set<String>>(emptySet()) }
    var searchQuery by rememberSaveable { mutableStateOf("") }
    var sortModeName by rememberSaveable { mutableStateOf(InboxSortMode.RECENT.name) }
    val sortMode = remember(sortModeName) {
        runCatching { InboxSortMode.valueOf(sortModeName) }.getOrDefault(InboxSortMode.RECENT)
    }

    var nowSecs by remember { mutableLongStateOf(System.currentTimeMillis() / 1000L) }
    LaunchedEffect(Unit) {
        while (isActive) {
            delay(30_000L)
            nowSecs = System.currentTimeMillis() / 1000L
        }
    }
    LaunchedEffect(status) {
        nowSecs = System.currentTimeMillis() / 1000L
    }

    LaunchedEffect(backgroundMonitorEnabled, credentials?.deviceId) {
        if (!backgroundMonitorEnabled && credentials != null) {
            repository.refreshStatus()
        }
    }
    DisposableEffect(lifecycleOwner, backgroundMonitorEnabled) {
        val obs = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME && !backgroundMonitorEnabled) {
                scope.launch { repository.refreshStatus() }
            }
        }
        lifecycleOwner.lifecycle.addObserver(obs)
        onDispose { lifecycleOwner.lifecycle.removeObserver(obs) }
    }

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

    val allPanes = status?.panes.orEmpty()
    val filteredPanes = remember(allPanes, searchQuery) {
        InboxGrouping.filterPanes(allPanes, searchQuery)
    }
    val recentPanes = remember(filteredPanes) {
        InboxGrouping.sortByRecentActivity(filteredPanes)
    }
    val sections = remember(filteredPanes) {
        InboxGrouping.groupPanes(filteredPanes)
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

    fun quickApprove(pane: RemotePaneSummary, action: ApprovalAction) {
        val paneId = pane.paneId
        if (paneId in busyPaneIds) return
        val approvalId = pane.approvalId ?: return
        scope.launch {
            busyPaneIds = busyPaneIds + paneId
            try {
                repository.approve(paneId, action, approvalId).onFailure { err ->
                    err.message?.let { snackbarHostState.showSnackbar(it) }
                }
            } finally {
                busyPaneIds = busyPaneIds - paneId
            }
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

                // Persistent search & sort dock (keeps keyboard focus intact across live SSE updates)
                if (allPanes.isNotEmpty() || searchQuery.isNotBlank()) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 10.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        InboxSearchBar(
                            query = searchQuery,
                            onQueryChange = { searchQuery = it },
                            onClear = { searchQuery = "" },
                        )
                        ZincSegmentedTabs(
                            labels = listOf(
                                stringResource(R.string.inbox_sort_recent),
                                stringResource(R.string.inbox_sort_by_state),
                            ),
                            selectedIndex = if (sortMode == InboxSortMode.RECENT) 0 else 1,
                            onSelect = { idx ->
                                sortModeName = if (idx == 0) {
                                    InboxSortMode.RECENT.name
                                } else {
                                    InboxSortMode.BY_STATE.name
                                }
                            },
                        )
                    }
                    HorizontalDivider(thickness = 1.dp, color = colors.border)
                }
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
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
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

                when {
                    allPanes.isEmpty() -> {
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
                    }

                    filteredPanes.isEmpty() -> {
                        item(key = "search_empty_state") {
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(top = 36.dp, start = 16.dp, end = 16.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Text(
                                    text = stringResource(R.string.inbox_search_empty_title),
                                    style = MaterialTheme.typography.titleMedium,
                                    color = colors.textPrimary,
                                )
                                Text(
                                    text = stringResource(R.string.inbox_search_empty_body, searchQuery.trim()),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = colors.textSecondary,
                                )
                                ZincSecondaryButton(
                                    text = stringResource(R.string.inbox_search_reset),
                                    onClick = { searchQuery = "" },
                                )
                            }
                        }
                    }

                    sortMode == InboxSortMode.RECENT -> {
                        item(key = "recent_list") {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(horizontal = 4.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Text(
                                        text = stringResource(R.string.inbox_sort_recent),
                                        style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
                                        color = colors.textSecondary,
                                    )
                                    val countText = if (searchQuery.isNotBlank()) {
                                        "${recentPanes.size} / ${allPanes.size}"
                                    } else {
                                        recentPanes.size.toString()
                                    }
                                    Text(
                                        text = countText,
                                        style = MaterialTheme.typography.labelMedium,
                                        color = colors.textMuted,
                                    )
                                }
                                PaneGroupSurface(
                                    panes = recentPanes,
                                    nowSecs = nowSecs,
                                    busyPaneIds = busyPaneIds,
                                    onOpenPane = onOpenPane,
                                    onQuickApprove = { pane -> quickApprove(pane, ApprovalAction.YES) },
                                    onQuickReject = { pane -> quickApprove(pane, ApprovalAction.NO) },
                                )
                            }
                        }
                    }

                    else -> {
                        sections.forEach { section ->
                            item(key = "section_${section.kind.name}") {
                                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    SectionHeader(
                                        kind = section.kind,
                                        count = section.panes.size,
                                    )
                                    PaneGroupSurface(
                                        panes = section.panes,
                                        nowSecs = nowSecs,
                                        busyPaneIds = busyPaneIds,
                                        onOpenPane = onOpenPane,
                                        onQuickApprove = { pane -> quickApprove(pane, ApprovalAction.YES) },
                                        onQuickReject = { pane -> quickApprove(pane, ApprovalAction.NO) },
                                    )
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
private fun InboxSearchBar(
    query: String,
    onQueryChange: (String) -> Unit,
    onClear: () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(10.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(40.dp)
            .clip(shape)
            .background(colors.inputBg)
            .border(1.dp, if (query.isNotEmpty()) colors.borderStrong else colors.border, shape)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            imageVector = Icons.Rounded.Search,
            contentDescription = null,
            tint = colors.textMuted,
            modifier = Modifier.size(18.dp),
        )
        Box(
            modifier = Modifier.weight(1f),
            contentAlignment = Alignment.CenterStart,
        ) {
            if (query.isEmpty()) {
                Text(
                    text = stringResource(R.string.inbox_search_placeholder),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.textMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            BasicTextField(
                value = query,
                onValueChange = onQueryChange,
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyMedium.copy(color = colors.textPrimary),
                cursorBrush = SolidColor(colors.textPrimary),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (query.isNotEmpty()) {
            Box(
                modifier = Modifier
                    .size(26.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .clickable(onClick = onClear),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = stringResource(R.string.inbox_search_clear),
                    tint = colors.textSecondary,
                    modifier = Modifier.size(16.dp),
                )
            }
        }
    }
}

@Composable
private fun PaneGroupSurface(
    panes: List<RemotePaneSummary>,
    nowSecs: Long,
    busyPaneIds: Set<String>,
    onOpenPane: (String) -> Unit,
    onQuickApprove: (RemotePaneSummary) -> Unit,
    onQuickReject: (RemotePaneSummary) -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val groupShape = RoundedCornerShape(12.dp)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(groupShape)
            .background(colors.surface)
            .border(1.dp, colors.border, groupShape),
    ) {
        panes.forEachIndexed { index, pane ->
            PaneRow(
                pane = pane,
                nowSecs = nowSecs,
                isBusy = pane.paneId in busyPaneIds,
                onClick = { onOpenPane(pane.paneId) },
                onQuickApprove = { onQuickApprove(pane) },
                onQuickReject = { onQuickReject(pane) },
            )
            if (index < panes.lastIndex) {
                HorizontalDivider(
                    thickness = 1.dp,
                    color = colors.border,
                    modifier = Modifier.padding(horizontal = 16.dp),
                )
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
    nowSecs: Long,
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
    val justNowLabel = stringResource(R.string.inbox_activity_now)
    val previewLines = remember(pane.previewLines) {
        TerminalLineFormatter.formatLines(pane.previewLines, wrapMode = true)
            .filterIsInstance<TerminalDisplayItem.TextLine>()
            .filter { it.text.isNotBlank() }
            .takeLast(2)
    }
    val timeLabel = remember(pane.state, pane.elapsedSecs, pane.lastActivityUnix, nowSecs, justNowLabel) {
        if (pane.state == PaneState.WORKING) {
            formatElapsed(pane.elapsedSecs) ?: formatLastActivity(pane.lastActivityUnix, nowSecs, justNowLabel)
        } else {
            formatLastActivity(pane.lastActivityUnix, nowSecs, justNowLabel) ?: formatElapsed(pane.elapsedSecs)
        }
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
            // Line 1: Agent + semantic state on left, tabular activity/elapsed + chevron on right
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
                    timeLabel?.let { label ->
                        Text(
                            text = label,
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

            // Line 3: Calm inline typographic metadata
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

            // Line 4: Clean terminal output preview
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
                        enabled = !isBusy && !pane.approvalId.isNullOrEmpty(),
                        icon = Icons.Rounded.Check,
                        containerColor = colors.waiting,
                        contentColor = Color(0xFF0A0A0C),
                        modifier = Modifier.weight(1f),
                    )
                    ZincCompactActionButton(
                        text = stringResource(R.string.action_no),
                        onClick = onQuickReject,
                        enabled = !isBusy && !pane.approvalId.isNullOrEmpty(),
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
