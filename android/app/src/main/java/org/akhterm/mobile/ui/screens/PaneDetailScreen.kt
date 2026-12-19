package org.akhterm.mobile.ui.screens

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.pm.PackageManager
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.automirrored.rounded.WrapText
import androidx.compose.material.icons.rounded.AttachFile
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.InsertDriveFile
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.PhotoCamera
import androidx.compose.material.icons.rounded.PhotoLibrary
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Undo
import androidx.compose.material.icons.rounded.VerticalAlignBottom
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.akhterm.mobile.R
import org.akhterm.mobile.data.model.ApprovalAction
import org.akhterm.mobile.data.model.ConnectionState
import org.akhterm.mobile.data.model.PaneArtifactInfo
import org.akhterm.mobile.data.model.PaneDiffResponse
import org.akhterm.mobile.data.model.PaneState
import org.akhterm.mobile.data.model.PaneTailResponse
import org.akhterm.mobile.data.model.TuiKey
import org.akhterm.mobile.data.network.ApiException
import org.akhterm.mobile.data.repository.RemoteRepository
import org.akhterm.mobile.domain.TerminalDisplayItem
import org.akhterm.mobile.domain.TerminalLineFormatter
import org.akhterm.mobile.ui.components.PaneStateInline
import org.akhterm.mobile.ui.components.TopBarActionButton
import org.akhterm.mobile.ui.components.ZincCompactActionButton
import org.akhterm.mobile.ui.components.tactileSurface
import org.akhterm.mobile.ui.theme.LocalAkhTermColors
import org.akhterm.mobile.ui.theme.TerminalMonoStyle
import org.akhterm.mobile.ui.artifacts.ArtifactGallerySheet
import org.akhterm.mobile.ui.upload.AttachmentHelper
import org.akhterm.mobile.ui.upload.CameraActionSheet
import org.akhterm.mobile.ui.upload.CameraCaptureTarget
import org.akhterm.mobile.ui.upload.PendingMediaDraft
import org.akhterm.mobile.ui.voice.VoicePromptController

private data class KeyBarItem(
    val labelRes: Int? = null,
    val rawLabel: String? = null,
    val key: TuiKey,
    val isDanger: Boolean = false,
)

private val TUI_KEYBAR_ITEMS = listOf(
    KeyBarItem(labelRes = R.string.key_enter, key = TuiKey.ENTER),
    KeyBarItem(labelRes = R.string.key_esc, key = TuiKey.ESC),
    KeyBarItem(labelRes = R.string.key_up, key = TuiKey.UP),
    KeyBarItem(labelRes = R.string.key_down, key = TuiKey.DOWN),
    KeyBarItem(labelRes = R.string.key_tab, key = TuiKey.TAB),
    KeyBarItem(labelRes = R.string.key_ctrl_c, key = TuiKey.CTRL_C, isDanger = true),
    KeyBarItem(rawLabel = "1", key = TuiKey.KEY_1),
    KeyBarItem(rawLabel = "2", key = TuiKey.KEY_2),
    KeyBarItem(rawLabel = "3", key = TuiKey.KEY_3),
)

@Composable
fun PaneDetailScreen(
    paneId: String,
    repository: RemoteRepository,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalAkhTermColors.current
    val scope = rememberCoroutineScope()
    val snackbarHostState = remember { SnackbarHostState() }
    val listState = rememberLazyListState()

    val status by repository.status.collectAsState()
    val summary = remember(status, paneId) {
        status?.panes?.firstOrNull { it.paneId == paneId }
    }

    var tail by remember(paneId) { mutableStateOf<PaneTailResponse?>(null) }
    var diffDialog by remember(paneId) { mutableStateOf<PaneDiffResponse?>(null) }
    var showUndoCpConfirm by remember(paneId) { mutableStateOf(false) }
    var isUndoingCp by remember(paneId) { mutableStateOf(false) }
    var sseFailed by remember(paneId) { mutableStateOf(false) }
    var streamEpoch by remember(paneId) { mutableIntStateOf(0) }
    var unauthorized by remember(paneId) { mutableStateOf(false) }
    var paneMissing by remember(paneId) { mutableStateOf(false) }
    var autoScroll by rememberSaveable { mutableStateOf(true) }
    var wrapMode by rememberSaveable { mutableStateOf(true) }
    var overflowExpanded by remember { mutableStateOf(false) }
    var attachMenuExpanded by remember { mutableStateOf(false) }
    var isUploading by remember { mutableStateOf(false) }
    var pendingCapturePath by rememberSaveable(paneId) { mutableStateOf<String?>(null) }
    var pendingCaptureName by rememberSaveable(paneId) { mutableStateOf<String?>(null) }
    var pendingMediaDraft by remember(paneId) { mutableStateOf<PendingMediaDraft?>(null) }
    var voiceForDraft by rememberSaveable(paneId) { mutableStateOf(false) }
    var draftVoiceAppend by remember(paneId) { mutableStateOf<String?>(null) }
    var artifacts by remember(paneId) { mutableStateOf<List<PaneArtifactInfo>>(emptyList()) }
    var artifactsLoading by remember(paneId) { mutableStateOf(false) }
    var showArtifactsSheet by remember(paneId) { mutableStateOf(false) }
    var promptText by rememberSaveable(paneId) { mutableStateOf("") }
    var isSending by remember { mutableStateOf(false) }

    val voicePromptText = stringResource(R.string.pane_voice_prompt)
    val voiceUnavailableText = stringResource(R.string.pane_voice_unavailable)
    val focusSentText = stringResource(R.string.pane_focus_sent)
    val cameraUnavailableText = stringResource(R.string.pane_camera_unavailable)
    val cameraDeniedText = stringResource(R.string.pane_camera_permission_denied)
    val uploadFailedText = stringResource(R.string.pane_upload_failed)
    val pickerUnavailableText = stringResource(R.string.pane_picker_unavailable)

    val speechLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.StartActivityForResult(),
    ) { result ->
        val spoken = VoicePromptController.extractSpokenText(result.resultCode, result.data)
        if (voiceForDraft) {
            voiceForDraft = false
            if (!spoken.isNullOrBlank()) draftVoiceAppend = spoken
        } else {
            promptText = VoicePromptController.appendSpokenPrompt(promptText, spoken)
        }
    }

    fun launchVoiceInput(forDraft: Boolean) {
        voiceForDraft = forDraft
        val intent = VoicePromptController.buildSpeechIntent(voicePromptText)
        try {
            speechLauncher.launch(intent)
        } catch (_: ActivityNotFoundException) {
            voiceForDraft = false
            scope.launch {
                withContext(Dispatchers.Main) {
                    snackbarHostState.showSnackbar(voiceUnavailableText)
                }
            }
        }
    }

    suspend fun refreshArtifacts(reportErrors: Boolean = false) {
        artifactsLoading = true
        try {
            repository.getPaneArtifacts(paneId)
                .onSuccess { res -> artifacts = res.artifacts }
                .onFailure { err ->
                    if (reportErrors) {
                        err.message?.let { snackbarHostState.showSnackbar(it) }
                    }
                }
        } finally {
            artifactsLoading = false
        }
    }

    suspend fun fetchTailOnce() {
        repository.getPaneTail(paneId, lines = 120)
            .onSuccess { fetched ->
                if (fetched.paneId != paneId || fetched.seq <= (tail?.seq ?: -1L)) return@onSuccess
                tail = fetched
                paneMissing = false
                unauthorized = false
            }
            .onFailure { err ->
                if (err is ApiException && err.httpCode == 404) {
                    paneMissing = true
                } else if (err is ApiException && err.httpCode == 401) {
                    unauthorized = true
                    repository.updateConnectionState(ConnectionState.UNAUTHORIZED, "HTTP 401 Unauthorized")
                }
            }
    }

    fun uploadPreparedDraft(draft: PendingMediaDraft, prompt: String?, enter: Boolean, restoreOnFailure: Boolean = true) {
        scope.launch {
            isUploading = true
            var succeeded = false
            try {
                repository.uploadPaneFile(
                    paneId = paneId,
                    fileName = draft.prepared.fileName,
                    mimeType = draft.prepared.mimeType,
                    bytes = draft.prepared.bytes,
                    insert = true,
                    enter = enter,
                    prompt = prompt,
                ).onSuccess { res ->
                    succeeded = true
                    val shownName = res.filename.ifBlank { draft.prepared.fileName }
                    val sizeLabel = AttachmentHelper.formatByteSize(
                        res.bytes.takeIf { it > 0 } ?: draft.prepared.bytes.size.toLong(),
                    )
                    snackbarHostState.showSnackbar(
                        context.getString(R.string.pane_upload_ok, shownName, sizeLabel),
                    )
                    delay(140L)
                    fetchTailOnce()
                }.onFailure { err ->
                    if (restoreOnFailure && pendingMediaDraft == null) {
                        pendingMediaDraft = draft
                    }
                    snackbarHostState.showSnackbar(err.message ?: uploadFailedText)
                }
            } finally {
                if (succeeded || !restoreOnFailure) {
                    draft.cleanupFile?.delete()
                }
                isUploading = false
            }
        }
    }

    fun handleSelectedUri(
        uri: Uri,
        fallbackName: String,
        openActionSheetForImages: Boolean,
        cleanupFile: java.io.File? = null,
    ) {
        scope.launch {
            isUploading = true
            val prepared = AttachmentHelper.readUriForUpload(context, uri, fallbackName)
                .getOrElse { err ->
                    cleanupFile?.delete()
                    isUploading = false
                    snackbarHostState.showSnackbar(err.message ?: uploadFailedText)
                    return@launch
                }
            val isImage = prepared.mimeType?.startsWith("image/", ignoreCase = true) == true ||
                prepared.fileName.substringAfterLast('.', "").lowercase() in setOf("jpg", "jpeg", "png", "webp", "gif")
            if (openActionSheetForImages && isImage) {
                isUploading = false
                pendingMediaDraft?.cleanupFile?.delete()
                pendingMediaDraft = PendingMediaDraft(prepared = prepared, cleanupFile = cleanupFile)
            } else {
                uploadPreparedDraft(
                    PendingMediaDraft(prepared = prepared, cleanupFile = cleanupFile),
                    prompt = null,
                    enter = false,
                    restoreOnFailure = false,
                )
            }
        }
    }

    val cameraLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.TakePicture(),
    ) { saved ->
        val path = pendingCapturePath
        val name = pendingCaptureName
        pendingCapturePath = null
        pendingCaptureName = null
        val file = path?.let { java.io.File(it) }
        if (saved && file != null && file.exists()) {
            val uri = runCatching { AttachmentHelper.uriForCachedFile(context, file) }.getOrNull()
            if (uri != null) {
                handleSelectedUri(uri, name ?: file.name, openActionSheetForImages = true, cleanupFile = file)
            } else {
                file.delete()
            }
        } else {
            file?.delete()
        }
    }

    fun launchCameraCapture() {
        try {
            val target = AttachmentHelper.createCameraCaptureTarget(context)
            pendingCapturePath = target.file.absolutePath
            pendingCaptureName = target.fileName
            cameraLauncher.launch(target.uri)
        } catch (_: Exception) {
            pendingCapturePath?.let { java.io.File(it).delete() }
            pendingCapturePath = null
            pendingCaptureName = null
            scope.launch { snackbarHostState.showSnackbar(cameraUnavailableText) }
        }
    }

    val cameraPermLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            launchCameraCapture()
        } else {
            scope.launch { snackbarHostState.showSnackbar(cameraDeniedText) }
        }
    }

    val imagePickerLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.GetContent(),
    ) { uri ->
        if (uri != null) {
            handleSelectedUri(uri, fallbackName = "image.jpg", openActionSheetForImages = true)
        }
    }

    val filePickerLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) {
            handleSelectedUri(uri, fallbackName = "upload.bin", openActionSheetForImages = true)
        }
    }

    LaunchedEffect(paneId) {
        fetchTailOnce()
        refreshArtifacts()
    }

    DisposableEffect(paneId, streamEpoch) {
        if (unauthorized || paneMissing) {
            onDispose {}
        } else {
            val stream = repository.openPaneTailStream(
                paneId = paneId,
                onTail = { incoming ->
                    scope.launch(Dispatchers.Main) {
                        sseFailed = false
                        paneMissing = false
                        if (incoming.paneId == paneId && incoming.seq > (tail?.seq ?: -1L)) {
                            tail = incoming
                        }
                    }
                },
                onError = { _, code ->
                    scope.launch(Dispatchers.Main) {
                        when (code) {
                            404 -> paneMissing = true
                            401 -> {
                                unauthorized = true
                                repository.updateConnectionState(ConnectionState.UNAUTHORIZED, "HTTP 401 Unauthorized")
                            }
                            else -> sseFailed = true
                        }
                    }
                },
            )
            onDispose {
                stream?.cancel()
            }
        }
    }

    LaunchedEffect(paneId, sseFailed, unauthorized, paneMissing) {
        if (!sseFailed || unauthorized || paneMissing) return@LaunchedEffect
        var ticks = 0
        while (isActive && sseFailed && !unauthorized && !paneMissing) {
            delay(3_000L)
            fetchTailOnce()
            ticks += 1
            if (ticks % 2 == 0 && !unauthorized && !paneMissing) {
                sseFailed = false
                streamEpoch += 1
                break
            }
        }
    }

    val rawLines = tail?.lines ?: summary?.previewLines.orEmpty()
    val displayItems = remember(rawLines, wrapMode) {
        TerminalLineFormatter.formatLines(rawLines, wrapMode = wrapMode)
    }
    val currentState = tail?.state ?: summary?.state ?: PaneState.IDLE
    val currentApprovalId = if (tail != null) tail?.approvalId else summary?.approvalId
    val currentSnippet = if (tail != null) tail?.approvalSnippet else summary?.approvalSnippet

    LaunchedEffect(paneId, currentState) {
        if (currentState == PaneState.DONE || currentState == PaneState.WAITING) {
            refreshArtifacts()
        }
    }

    LaunchedEffect(listState) {
        snapshotFlow {
            val info = listState.layoutInfo
            val lastVisible = info.visibleItemsInfo.lastOrNull()?.index ?: -1
            val atBottom = info.totalItemsCount == 0 || lastVisible >= info.totalItemsCount - 2
            listState.isScrollInProgress to atBottom
        }.collect { (scrolling, atBottom) ->
            if (scrolling && !atBottom && autoScroll) {
                autoScroll = false
            } else if (!scrolling && atBottom && !autoScroll && listState.layoutInfo.totalItemsCount > 0) {
                autoScroll = true
            }
        }
    }

    LaunchedEffect(tail?.seq, displayItems.size, autoScroll) {
        if (autoScroll && displayItems.isNotEmpty() && !listState.isScrollInProgress) {
            listState.scrollToItem(displayItems.lastIndex)
        }
    }

    fun sendApproval(action: ApprovalAction) {
        scope.launch {
            isSending = true
            repository.approve(paneId, action, currentApprovalId)
                .onSuccess { fetchTailOnce() }
                .onFailure { err ->
                    err.message?.let { snackbarHostState.showSnackbar(it) }
                }
            isSending = false
        }
    }

    fun sendKey(key: TuiKey) {
        scope.launch {
            repository.sendKey(paneId, key)
                .onSuccess {
                    delay(120L)
                    fetchTailOnce()
                }
                .onFailure { err ->
                    err.message?.let { snackbarHostState.showSnackbar(it) }
                }
        }
    }

    fun sendPrompt() {
        val text = promptText
        if (text.isBlank() || isSending) return
        scope.launch {
            isSending = true
            repository.sendPrompt(paneId, text, enter = true)
                .onSuccess {
                    if (promptText == text) promptText = ""
                    delay(120L)
                    fetchTailOnce()
                }
                .onFailure { err ->
                    err.message?.let { snackbarHostState.showSnackbar(it) }
                }
            isSending = false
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
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    TopBarActionButton(
                        icon = Icons.AutoMirrored.Rounded.ArrowBack,
                        contentDescription = stringResource(R.string.pane_back),
                        onClick = onBack,
                        tint = colors.textPrimary,
                    )

                    Column(
                        modifier = Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(1.dp),
                    ) {
                        Text(
                            text = summary?.tabTitle ?: "Pane #$paneId",
                            style = MaterialTheme.typography.titleMedium,
                            color = colors.textPrimary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            PaneStateInline(
                                agent = summary?.agent,
                                state = currentState,
                            )
                            summary?.branchBadge?.takeIf { it.isNotBlank() }?.let { branch ->
                                Text(
                                    text = "·",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.textMuted,
                                )
                                Text(
                                    text = branch,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.textMuted,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }

                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Box {
                            TopBarActionButton(
                                icon = Icons.Rounded.PhotoLibrary,
                                contentDescription = stringResource(R.string.pane_artifacts),
                                onClick = {
                                    showArtifactsSheet = true
                                    scope.launch { refreshArtifacts(reportErrors = true) }
                                },
                                active = artifacts.isNotEmpty(),
                            )
                            if (artifacts.isNotEmpty()) {
                                Box(
                                    modifier = Modifier
                                        .align(Alignment.TopEnd)
                                        .padding(top = 2.dp, end = 2.dp)
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(colors.working)
                                        .padding(horizontal = 4.dp, vertical = 1.dp),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Text(
                                        text = if (artifacts.size > 99) "99+" else artifacts.size.toString(),
                                        style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.Bold),
                                        color = Color(0xFF0A0A0C),
                                    )
                                }
                            }
                        }
                        TopBarActionButton(
                            icon = Icons.AutoMirrored.Rounded.WrapText,
                            contentDescription = stringResource(
                                if (wrapMode) R.string.pane_wrap_on else R.string.pane_wrap_off,
                            ),
                            onClick = { wrapMode = !wrapMode },
                            active = wrapMode,
                        )
                        TopBarActionButton(
                            icon = Icons.Rounded.VerticalAlignBottom,
                            contentDescription = stringResource(
                                if (autoScroll) R.string.pane_autoscroll_on else R.string.pane_autoscroll_off,
                            ),
                            onClick = { autoScroll = !autoScroll },
                            active = autoScroll,
                        )
                        Box {
                            TopBarActionButton(
                                icon = Icons.Rounded.MoreVert,
                                contentDescription = stringResource(R.string.pane_more_actions),
                                onClick = { overflowExpanded = true },
                            )
                            DropdownMenu(
                                expanded = overflowExpanded,
                                onDismissRequest = { overflowExpanded = false },
                                containerColor = colors.surface,
                            ) {
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            text = stringResource(R.string.inbox_refresh),
                                            color = colors.textPrimary,
                                        )
                                    },
                                    leadingIcon = {
                                        Icon(
                                            imageVector = Icons.Rounded.Refresh,
                                            contentDescription = null,
                                            tint = colors.textSecondary,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    },
                                    onClick = {
                                        overflowExpanded = false
                                        scope.launch { fetchTailOnce() }
                                    },
                                )
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            text = stringResource(R.string.pane_diff),
                                            color = colors.textPrimary,
                                        )
                                    },
                                    leadingIcon = {
                                        Icon(
                                            imageVector = Icons.Rounded.Code,
                                            contentDescription = null,
                                            tint = colors.textSecondary,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    },
                                    onClick = {
                                        overflowExpanded = false
                                        scope.launch {
                                            repository.getPaneDiff(paneId)
                                                .onSuccess { diffDialog = it }
                                                .onFailure { err ->
                                                    err.message?.let { snackbarHostState.showSnackbar(it) }
                                                }
                                        }
                                    },
                                )
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            text = stringResource(R.string.pane_undo_cp),
                                            color = colors.textPrimary,
                                        )
                                    },
                                    leadingIcon = {
                                        Icon(
                                            imageVector = Icons.Rounded.Undo,
                                            contentDescription = null,
                                            tint = colors.textSecondary,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    },
                                    onClick = {
                                        overflowExpanded = false
                                        if (!isUndoingCp) {
                                            showUndoCpConfirm = true
                                        }
                                    },
                                )
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            text = stringResource(R.string.pane_focus_desktop),
                                            color = colors.textPrimary,
                                        )
                                    },
                                    leadingIcon = {
                                        Icon(
                                            imageVector = Icons.Rounded.DesktopWindows,
                                            contentDescription = null,
                                            tint = colors.textSecondary,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    },
                                    onClick = {
                                        overflowExpanded = false
                                        scope.launch {
                                            repository.focusPane(paneId)
                                                .onSuccess { snackbarHostState.showSnackbar(focusSentText) }
                                                .onFailure { err ->
                                                    err.message?.let { snackbarHostState.showSnackbar(it) }
                                                }
                                        }
                                    },
                                )
                            }
                        }
                    }
                }
                HorizontalDivider(thickness = 1.dp, color = colors.border)
            }
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .navigationBarsPadding()
                .imePadding(),
        ) {
            // Terminal output viewport
            val terminalShape = RoundedCornerShape(10.dp)
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(horizontal = 10.dp, vertical = 8.dp)
                    .clip(terminalShape)
                    .background(colors.terminalBackground)
                    .border(1.dp, colors.terminalDivider, terminalShape),
            ) {
                when {
                    paneMissing -> {
                        Text(
                            text = stringResource(R.string.pane_not_found),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.error,
                            modifier = Modifier
                                .align(Alignment.Center)
                                .padding(16.dp),
                        )
                    }

                    displayItems.isEmpty() -> {
                        Text(
                            text = stringResource(R.string.pane_empty_tail),
                            style = TerminalMonoStyle,
                            color = colors.textMuted,
                            modifier = Modifier
                                .align(Alignment.Center)
                                .padding(16.dp),
                        )
                    }

                    wrapMode -> {
                        SelectionContainer {
                            LazyColumn(
                                state = listState,
                                modifier = Modifier.fillMaxSize(),
                                contentPadding = PaddingValues(12.dp),
                                verticalArrangement = Arrangement.spacedBy(2.dp),
                            ) {
                                itemsIndexed(displayItems) { _, item ->
                                    when (item) {
                                        TerminalDisplayItem.Divider -> {
                                            HorizontalDivider(
                                                thickness = 1.dp,
                                                color = colors.terminalDivider,
                                                modifier = Modifier.padding(vertical = 6.dp),
                                            )
                                        }

                                        is TerminalDisplayItem.TextLine -> {
                                            Text(
                                                text = item.text,
                                                style = TerminalMonoStyle,
                                                color = colors.terminalText,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }

                    else -> {
                        SelectionContainer {
                            Box(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .horizontalScroll(rememberScrollState()),
                            ) {
                                LazyColumn(
                                    state = listState,
                                    modifier = Modifier.fillMaxHeight(),
                                    contentPadding = PaddingValues(12.dp),
                                    verticalArrangement = Arrangement.spacedBy(2.dp),
                                ) {
                                    itemsIndexed(displayItems) { _, item ->
                                        if (item is TerminalDisplayItem.TextLine) {
                                            Text(
                                                text = item.text,
                                                style = TerminalMonoStyle,
                                                color = colors.terminalText,
                                                softWrap = false,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Focused approval dock
            if (currentState == PaneState.WAITING) {
                val approvalShape = RoundedCornerShape(10.dp)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(IntrinsicSize.Min)
                        .padding(horizontal = 10.dp, vertical = 4.dp)
                        .clip(approvalShape)
                        .background(colors.surface)
                        .border(1.dp, colors.waiting.copy(alpha = 0.45f), approvalShape),
                ) {
                    Box(
                        modifier = Modifier
                            .width(3.dp)
                            .fillMaxHeight()
                            .background(colors.waiting),
                    )
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            text = stringResource(R.string.pane_approval_header),
                            style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
                            color = colors.waiting,
                        )
                        if (!currentSnippet.isNullOrBlank()) {
                            Text(
                                text = currentSnippet,
                                style = TerminalMonoStyle,
                                color = colors.textPrimary,
                                maxLines = 3,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            ZincCompactActionButton(
                                text = stringResource(R.string.action_yes),
                                onClick = { sendApproval(ApprovalAction.YES) },
                                enabled = !isSending && !currentApprovalId.isNullOrEmpty(),
                                containerColor = colors.waiting,
                                contentColor = Color(0xFF0A0A0C),
                                modifier = Modifier.weight(1f),
                            )
                            ZincCompactActionButton(
                                text = stringResource(R.string.action_yes_save),
                                onClick = { sendApproval(ApprovalAction.YES_SAVE) },
                                enabled = !isSending && !currentApprovalId.isNullOrEmpty(),
                                containerColor = colors.surfaceElevated,
                                borderColor = colors.border,
                                contentColor = colors.textPrimary,
                                modifier = Modifier.weight(1.3f),
                            )
                            ZincCompactActionButton(
                                text = stringResource(R.string.action_no),
                                onClick = { sendApproval(ApprovalAction.NO) },
                                enabled = !isSending && !currentApprovalId.isNullOrEmpty(),
                                containerColor = Color.Transparent,
                                borderColor = colors.error.copy(alpha = 0.45f),
                                contentColor = colors.error,
                            )
                        }
                    }
                }
            }

            HorizontalDivider(thickness = 1.dp, color = colors.border)

            // Tactile monochrome TUI keybar
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 10.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                TUI_KEYBAR_ITEMS.forEach { item ->
                    val label = item.labelRes?.let { stringResource(it) } ?: item.rawLabel.orEmpty()
                    val keyShape = RoundedCornerShape(8.dp)
                    Box(
                        modifier = Modifier
                            .tactileSurface(
                                shape = keyShape,
                                backgroundColor = if (item.isDanger) {
                                    colors.error.copy(alpha = 0.10f)
                                } else {
                                    colors.surfaceElevated
                                },
                                borderColor = if (item.isDanger) {
                                    colors.error.copy(alpha = 0.40f)
                                } else {
                                    colors.border
                                },
                                onClick = { sendKey(item.key) },
                            )
                            .padding(horizontal = 12.dp, vertical = 7.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = label,
                            style = MaterialTheme.typography.labelMedium.copy(
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Medium,
                            ),
                            color = if (item.isDanger) colors.error else colors.textPrimary,
                        )
                    }
                }
            }

            // Sleek integrated prompt composer
            val composerShape = RoundedCornerShape(14.dp)
            val canSend = promptText.isNotBlank() && !isSending
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 10.dp, end = 10.dp, bottom = 10.dp)
                    .clip(composerShape)
                    .background(colors.inputBg)
                    .border(1.dp, colors.border, composerShape)
                    .padding(start = 6.dp, end = 6.dp, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Box {
                    if (isUploading) {
                        Box(
                            modifier = Modifier.size(38.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(18.dp),
                                strokeWidth = 2.dp,
                                color = colors.textPrimary,
                            )
                        }
                    } else {
                        TopBarActionButton(
                            icon = Icons.Rounded.AttachFile,
                            contentDescription = stringResource(R.string.pane_attach),
                            onClick = { attachMenuExpanded = true },
                        )
                    }
                    DropdownMenu(
                        expanded = attachMenuExpanded,
                        onDismissRequest = { attachMenuExpanded = false },
                        containerColor = colors.surface,
                    ) {
                        DropdownMenuItem(
                            text = {
                                Text(
                                    text = stringResource(R.string.pane_attach_camera),
                                    color = colors.textPrimary,
                                )
                            },
                            leadingIcon = {
                                Icon(
                                    imageVector = Icons.Rounded.PhotoCamera,
                                    contentDescription = null,
                                    tint = colors.textSecondary,
                                    modifier = Modifier.size(18.dp),
                                )
                            },
                            onClick = {
                                attachMenuExpanded = false
                                val hasCam = ContextCompat.checkSelfPermission(
                                    context,
                                    Manifest.permission.CAMERA,
                                ) == PackageManager.PERMISSION_GRANTED
                                if (hasCam) {
                                    launchCameraCapture()
                                } else {
                                    cameraPermLauncher.launch(Manifest.permission.CAMERA)
                                }
                            },
                        )
                        DropdownMenuItem(
                            text = {
                                Text(
                                    text = stringResource(R.string.pane_attach_gallery),
                                    color = colors.textPrimary,
                                )
                            },
                            leadingIcon = {
                                Icon(
                                    imageVector = Icons.Rounded.Image,
                                    contentDescription = null,
                                    tint = colors.textSecondary,
                                    modifier = Modifier.size(18.dp),
                                )
                            },
                            onClick = {
                                attachMenuExpanded = false
                                runCatching { imagePickerLauncher.launch("image/*") }
                                    .onFailure { scope.launch { snackbarHostState.showSnackbar(pickerUnavailableText) } }
                            },
                        )
                        DropdownMenuItem(
                            text = {
                                Text(
                                    text = stringResource(R.string.pane_attach_file),
                                    color = colors.textPrimary,
                                )
                            },
                            leadingIcon = {
                                Icon(
                                    imageVector = Icons.Rounded.InsertDriveFile,
                                    contentDescription = null,
                                    tint = colors.textSecondary,
                                    modifier = Modifier.size(18.dp),
                                )
                            },
                            onClick = {
                                attachMenuExpanded = false
                                runCatching { filePickerLauncher.launch(arrayOf("*/*")) }
                                    .onFailure { scope.launch { snackbarHostState.showSnackbar(pickerUnavailableText) } }
                            },
                        )
                    }
                }

                Box(
                    modifier = Modifier
                        .weight(1f)
                        .padding(vertical = 6.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    if (promptText.isEmpty()) {
                        Text(
                            text = stringResource(R.string.pane_prompt_placeholder),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.textMuted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    BasicTextField(
                        value = promptText,
                        onValueChange = { promptText = it },
                        textStyle = MaterialTheme.typography.bodyMedium.copy(color = colors.textPrimary),
                        cursorBrush = SolidColor(colors.textPrimary),
                        maxLines = 4,
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                        keyboardActions = KeyboardActions(onSend = { sendPrompt() }),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }

                TopBarActionButton(
                    icon = Icons.Rounded.Mic,
                    contentDescription = stringResource(R.string.pane_voice_input),
                    onClick = { launchVoiceInput(forDraft = false) },
                )

                Box(
                    modifier = Modifier
                        .size(36.dp)
                        .tactileSurface(
                            shape = RoundedCornerShape(10.dp),
                            backgroundColor = if (canSend) colors.textPrimary else colors.surfaceElevated,
                            enabled = canSend,
                            onClick = { sendPrompt() },
                        ),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Rounded.Send,
                        contentDescription = stringResource(R.string.pane_send),
                        tint = if (canSend) colors.background else colors.textMuted,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }
        }
    }

    diffDialog?.let { diff ->
        AlertDialog(
            onDismissRequest = { diffDialog = null },
            containerColor = colors.surface,
            titleContentColor = colors.textPrimary,
            title = {
                Text(
                    text = stringResource(R.string.pane_diff_title, diff.branch.ifBlank { diff.paneId }),
                    style = MaterialTheme.typography.titleMedium,
                )
            },
            text = {
                Column {
                    if (diff.truncated) {
                        Text(
                            text = stringResource(R.string.pane_truncated),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.waiting,
                            modifier = Modifier.padding(bottom = 8.dp),
                        )
                    }
                    val renderedLines = remember(diff.diff, diff.files) {
                        when {
                            diff.diff.isNotBlank() -> diff.diff.lines()
                            diff.files.isNotEmpty() -> diff.files
                            else -> emptyList()
                        }
                    }
                    SelectionContainer {
                        if (renderedLines.isEmpty()) {
                            Text(
                                text = stringResource(R.string.pane_diff_empty),
                                style = TerminalMonoStyle,
                                color = colors.textSecondary,
                            )
                        } else {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .heightIn(max = 380.dp)
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(colors.terminalBackground)
                                    .horizontalScroll(rememberScrollState()),
                            ) {
                                LazyColumn(
                                    contentPadding = PaddingValues(10.dp),
                                    verticalArrangement = Arrangement.spacedBy(1.dp),
                                ) {
                                    itemsIndexed(renderedLines) { _, line ->
                                        val lineColor = when {
                                            line.startsWith("+") && !line.startsWith("+++") -> colors.done
                                            line.startsWith("-") && !line.startsWith("---") -> colors.error
                                            line.startsWith("@@") -> colors.working
                                            else -> colors.terminalText
                                        }
                                        Text(
                                            text = line,
                                            style = TerminalMonoStyle,
                                            color = lineColor,
                                            softWrap = false,
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { diffDialog = null }) {
                    Text(
                        text = stringResource(R.string.pane_close),
                        color = colors.textPrimary,
                    )
                }
            },
        )
    }

    if (showUndoCpConfirm) {
        AlertDialog(
            onDismissRequest = { if (!isUndoingCp) showUndoCpConfirm = false },
            containerColor = colors.surface,
            titleContentColor = colors.textPrimary,
            textContentColor = colors.textSecondary,
            title = {
                Text(
                    text = stringResource(R.string.pane_undo_cp_confirm_title),
                    style = MaterialTheme.typography.titleMedium,
                )
            },
            text = {
                Text(
                    text = stringResource(R.string.pane_undo_cp_confirm_body),
                    style = MaterialTheme.typography.bodyMedium,
                )
            },
            dismissButton = {
                TextButton(
                    enabled = !isUndoingCp,
                    onClick = { showUndoCpConfirm = false },
                ) {
                    Text(
                        text = stringResource(R.string.settings_cancel),
                        color = colors.textSecondary,
                    )
                }
            },
            confirmButton = {
                TextButton(
                    enabled = !isUndoingCp,
                    onClick = {
                        showUndoCpConfirm = false
                        isUndoingCp = true
                        scope.launch {
                            try {
                                repository.undoPaneCheckpoint(paneId)
                                    .onSuccess { res ->
                                        snackbarHostState.showSnackbar(
                                            context.getString(R.string.pane_undo_cp_ok, res.shortSha),
                                        )
                                        fetchTailOnce()
                                    }
                                    .onFailure { err ->
                                        err.message?.let { snackbarHostState.showSnackbar(it) }
                                    }
                            } finally {
                                isUndoingCp = false
                            }
                        }
                    },
                ) {
                    Text(
                        text = stringResource(R.string.pane_undo_cp),
                        color = colors.error,
                    )
                }
            },
        )
    }

    pendingMediaDraft?.let { draft ->
        CameraActionSheet(
            draft = draft,
            voiceTextAppend = draftVoiceAppend,
            onVoiceConsumed = { draftVoiceAppend = null },
            onRequestVoice = { launchVoiceInput(forDraft = true) },
            onDismiss = {
                draft.cleanupFile?.delete()
                pendingMediaDraft = null
            },
            onSubmit = { prompt, enter ->
                pendingMediaDraft = null
                uploadPreparedDraft(draft, prompt, enter)
            },
        )
    }

    if (showArtifactsSheet) {
        ArtifactGallerySheet(
            paneId = paneId,
            artifacts = artifacts,
            isLoading = artifactsLoading,
            repository = repository,
            onRefresh = { scope.launch { refreshArtifacts(reportErrors = true) } },
            onDismiss = { showArtifactsSheet = false },
        )
    }
}
