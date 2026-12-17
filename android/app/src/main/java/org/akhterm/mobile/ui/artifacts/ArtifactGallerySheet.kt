package org.akhterm.mobile.ui.artifacts

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import org.akhterm.mobile.R
import org.akhterm.mobile.data.model.PaneArtifactInfo
import org.akhterm.mobile.data.repository.RemoteRepository
import org.akhterm.mobile.ui.components.TopBarActionButton
import org.akhterm.mobile.ui.components.ZincCompactActionButton
import org.akhterm.mobile.ui.components.tactileSurface
import org.akhterm.mobile.ui.theme.LocalAkhTermColors
import org.akhterm.mobile.ui.theme.TerminalMonoStyle
import org.akhterm.mobile.ui.upload.AttachmentHelper

private const val MAX_TEXT_PREVIEW_BYTES = 64 * 1024
private const val MAX_THUMBS_CACHED = 30
private const val MAX_DISK_CACHE_FILES = 60

private fun artifactCacheKey(item: PaneArtifactInfo): String =
    "${item.id}:${item.mtimeUnix}:${item.bytes}"

private fun artifactCacheFile(cacheDir: java.io.File, item: PaneArtifactInfo): java.io.File {
    val dir = java.io.File(cacheDir, "artifacts").apply { mkdirs() }
    val safeId = item.id.replace(Regex("[^a-zA-Z0-9_-]"), "")
    return java.io.File(dir, "${safeId}_${item.mtimeUnix}_${item.bytes}.bin")
}

private suspend fun fetchArtifactCached(
    cacheDir: java.io.File,
    paneId: String,
    item: PaneArtifactInfo,
    repository: RemoteRepository,
): Result<ByteArray> {
    val file = artifactCacheFile(cacheDir, item)
    val cached = withContext(Dispatchers.IO) {
        if (file.isFile && file.length() == item.bytes) runCatching { file.readBytes() }.getOrNull() else null
    }
    if (cached != null) return Result.success(cached)
    val downloaded = repository.downloadPaneArtifact(paneId, item.id)
    downloaded.onSuccess { bytes ->
        withContext(Dispatchers.IO) {
            runCatching {
                file.writeBytes(bytes)
                val files = file.parentFile?.listFiles()?.sortedByDescending { it.lastModified() }.orEmpty()
                if (files.size > MAX_DISK_CACHE_FILES) {
                    files.drop(MAX_DISK_CACHE_FILES).forEach { it.delete() }
                }
            }
        }
    }
    return downloaded
}

private fun safeUtf8Slice(bytes: ByteArray, maxBytes: Int): Pair<String, Boolean> {
    if (bytes.size <= maxBytes) return bytes.toString(Charsets.UTF_8) to false
    var end = maxBytes
    while (end > 0 && (bytes[end].toInt() and 0xC0) == 0x80) {
        end -= 1
    }
    if (end == 0) end = maxBytes
    return bytes.copyOf(end).toString(Charsets.UTF_8) to true
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ArtifactGallerySheet(
    paneId: String,
    artifacts: List<PaneArtifactInfo>,
    isLoading: Boolean,
    repository: RemoteRepository,
    onRefresh: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val sheetSnackbar = remember { SnackbarHostState() }
    val thumbCache = remember(paneId) { mutableStateMapOf<String, ImageBitmap>() }
    val failedThumbs = remember(paneId) { mutableStateMapOf<String, Boolean>() }
    val thumbGate = remember(paneId) { Semaphore(3) }
    var inspecting by remember { mutableStateOf<Pair<PaneArtifactInfo, ByteArray>?>(null) }
    var loadingId by remember { mutableStateOf<String?>(null) }

    val downloadErrText = stringResource(R.string.artifacts_download_failed)
    val shareErrText = stringResource(R.string.artifacts_share_failed)
    val saveErrText = stringResource(R.string.artifacts_save_failed)

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.surface,
        contentColor = colors.textPrimary,
    ) {
        Box(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .padding(horizontal = 16.dp, vertical = 6.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = stringResource(R.string.artifacts_sheet_title, artifacts.size),
                        style = MaterialTheme.typography.titleMedium,
                        color = colors.textPrimary,
                    )
                    if (isLoading && artifacts.isNotEmpty()) {
                        Box(modifier = Modifier.size(38.dp), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(18.dp),
                                strokeWidth = 2.dp,
                                color = colors.textPrimary,
                            )
                        }
                    } else {
                        TopBarActionButton(
                            icon = Icons.Rounded.Refresh,
                            contentDescription = stringResource(R.string.inbox_refresh),
                            onClick = onRefresh,
                        )
                    }
                }

                when {
                    isLoading && artifacts.isEmpty() -> {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(140.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(24.dp),
                                strokeWidth = 2.dp,
                                color = colors.textPrimary,
                            )
                        }
                    }

                    artifacts.isEmpty() -> {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(vertical = 28.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = stringResource(R.string.artifacts_empty),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.textMuted,
                            )
                        }
                    }

                    else -> {
                        LazyColumn(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 120.dp, max = 440.dp),
                            contentPadding = PaddingValues(bottom = 16.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            items(artifacts, key = { artifactCacheKey(it) }) { item ->
                                val key = artifactCacheKey(item)
                                if (item.isImage && !thumbCache.containsKey(key) && !failedThumbs.containsKey(key)) {
                                    LaunchedEffect(key) {
                                        thumbGate.withPermit {
                                            fetchArtifactCached(context.cacheDir, paneId, item, repository)
                                                .onSuccess { raw ->
                                                    val bmp = withContext(Dispatchers.Default) {
                                                        AttachmentHelper.decodeSampledBitmap(raw, maxDimension = 256)?.asImageBitmap()
                                                    }
                                                    if (bmp != null) {
                                                        if (thumbCache.size >= MAX_THUMBS_CACHED) {
                                                            thumbCache.keys.firstOrNull()?.let { thumbCache.remove(it) }
                                                        }
                                                        thumbCache[key] = bmp
                                                    } else {
                                                        failedThumbs[key] = true
                                                    }
                                                }
                                                .onFailure { failedThumbs[key] = true }
                                        }
                                    }
                                }
                                ArtifactRowCard(
                                    item = item,
                                    sourceLabel = localizedSourceLabel(item.source),
                                    thumbnail = thumbCache[key],
                                    isBusy = loadingId == item.id,
                                    onClick = {
                                        if (loadingId != null) return@ArtifactRowCard
                                        loadingId = item.id
                                        scope.launch {
                                            fetchArtifactCached(context.cacheDir, paneId, item, repository)
                                                .onSuccess { bytes -> inspecting = item to bytes }
                                                .onFailure { err ->
                                                    sheetSnackbar.showSnackbar(err.message ?: downloadErrText)
                                                }
                                            loadingId = null
                                        }
                                    },
                                )
                            }
                        }
                    }
                }
            }

            SnackbarHost(
                hostState = sheetSnackbar,
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .navigationBarsPadding(),
            )
        }
    }

    inspecting?.let { (artifact, bytes) ->
        ArtifactLightboxDialog(
            artifact = artifact,
            bytes = bytes,
            shareErrText = shareErrText,
            saveErrText = saveErrText,
            onDismiss = { inspecting = null },
        )
    }
}

@Composable
private fun localizedSourceLabel(source: String): String = when (source) {
    "tail" -> stringResource(R.string.artifacts_src_tail)
    "git" -> stringResource(R.string.artifacts_src_git)
    else -> stringResource(R.string.artifacts_src_workspace)
}

@Composable
private fun ArtifactRowCard(
    item: PaneArtifactInfo,
    sourceLabel: String,
    thumbnail: ImageBitmap?,
    isBusy: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(10.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .tactileSurface(
                shape = shape,
                backgroundColor = colors.surfaceElevated,
                borderColor = colors.border,
                onClick = onClick,
            )
            .padding(10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(
            modifier = Modifier
                .size(52.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(colors.terminalBackground)
                .border(1.dp, colors.border, RoundedCornerShape(8.dp)),
            contentAlignment = Alignment.Center,
        ) {
            when {
                isBusy -> CircularProgressIndicator(
                    modifier = Modifier.size(18.dp),
                    strokeWidth = 2.dp,
                    color = colors.textPrimary,
                )
                thumbnail != null -> Image(
                    bitmap = thumbnail,
                    contentDescription = item.name,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxSize(),
                )
                else -> Icon(
                    imageVector = if (item.isImage) Icons.Rounded.Image else Icons.Rounded.Description,
                    contentDescription = null,
                    tint = colors.textSecondary,
                    modifier = Modifier.size(22.dp),
                )
            }
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = item.name,
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                color = colors.textPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = listOf(
                    sourceLabel,
                    AttachmentHelper.formatByteSize(item.bytes),
                    item.relPath.takeIf { it.isNotBlank() && it != item.name },
                ).filterNotNull().joinToString(" · "),
                style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                color = colors.textMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ArtifactLightboxDialog(
    artifact: PaneArtifactInfo,
    bytes: ByteArray,
    shareErrText: String,
    saveErrText: String,
    onDismiss: () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val dialogSnackbar = remember { SnackbarHostState() }
    val key = artifactCacheKey(artifact)

    var decodedReady by remember(key) { mutableStateOf(!artifact.isImage) }
    val fullBitmap by produceState<ImageBitmap?>(initialValue = null, key1 = key) {
        if (artifact.isImage) {
            value = withContext(Dispatchers.Default) {
                AttachmentHelper.decodeSampledBitmap(bytes, maxDimension = 2048)?.asImageBitmap()
            }
            decodedReady = true
        }
    }
    val textData = remember(key) {
        val m = artifact.mime
        if (!artifact.isImage && (m.startsWith("text/") || m.startsWith("application/json"))) {
            safeUtf8Slice(bytes, MAX_TEXT_PREVIEW_BYTES)
        } else {
            null
        }
    }

    var scale by remember(key) { mutableFloatStateOf(1f) }
    var offset by remember(key) { mutableStateOf(Offset.Zero) }
    var viewportSize by remember { mutableStateOf(IntSize.Zero) }
    var isSharing by remember { mutableStateOf(false) }
    var isSaving by remember { mutableStateOf(false) }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color(0xFF09090B))
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            Column(modifier = Modifier.fillMaxSize()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = artifact.name,
                            style = MaterialTheme.typography.titleMedium,
                            color = Color(0xFFFAFAFA),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = "${AttachmentHelper.formatByteSize(artifact.bytes)} · ${artifact.mime.substringBefore(';')}",
                            style = MaterialTheme.typography.bodySmall,
                            color = Color(0xFFA1A1AA),
                        )
                    }
                    TopBarActionButton(
                        icon = Icons.Rounded.Close,
                        contentDescription = stringResource(R.string.pane_close),
                        onClick = onDismiss,
                        tint = Color(0xFFFAFAFA),
                    )
                }

                Box(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .padding(horizontal = 8.dp)
                        .onSizeChanged { viewportSize = it },
                    contentAlignment = Alignment.Center,
                ) {
                    when {
                        artifact.isImage && !decodedReady -> {
                            CircularProgressIndicator(
                                modifier = Modifier.size(28.dp),
                                strokeWidth = 2.dp,
                                color = Color(0xFFFAFAFA),
                            )
                        }

                        fullBitmap != null -> {
                            Image(
                                bitmap = fullBitmap!!,
                                contentDescription = artifact.name,
                                contentScale = ContentScale.Fit,
                                modifier = Modifier
                                    .fillMaxSize()
                                    .pointerInput(key) {
                                        detectTapGestures(
                                            onDoubleTap = {
                                                scale = if (scale > 1.2f) 1f else 2.5f
                                                offset = Offset.Zero
                                            },
                                        )
                                    }
                                    .pointerInput(key) {
                                        detectTransformGestures { _, pan, zoom, _ ->
                                            val next = (scale * zoom).coerceIn(1f, 5f)
                                            scale = next
                                            if (next > 1f) {
                                                val maxX = viewportSize.width * (next - 1f) / 2f
                                                val maxY = viewportSize.height * (next - 1f) / 2f
                                                offset = Offset(
                                                    (offset.x + pan.x).coerceIn(-maxX, maxX),
                                                    (offset.y + pan.y).coerceIn(-maxY, maxY),
                                                )
                                            } else {
                                                offset = Offset.Zero
                                            }
                                        }
                                    }
                                    .graphicsLayer(
                                        scaleX = scale,
                                        scaleY = scale,
                                        translationX = offset.x,
                                        translationY = offset.y,
                                    ),
                            )
                        }

                        textData != null -> {
                            val (previewText, truncated) = textData
                            SelectionContainer {
                                Column(
                                    modifier = Modifier
                                        .fillMaxSize()
                                        .clip(RoundedCornerShape(10.dp))
                                        .background(colors.terminalBackground)
                                        .verticalScroll(rememberScrollState())
                                        .padding(12.dp),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    if (truncated) {
                                        Text(
                                            text = stringResource(R.string.artifacts_text_truncated),
                                            style = MaterialTheme.typography.bodySmall,
                                            color = colors.waiting,
                                        )
                                    }
                                    Text(
                                        text = previewText,
                                        style = TerminalMonoStyle,
                                        color = colors.terminalText,
                                    )
                                }
                            }
                        }

                        else -> {
                            Column(
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.Description,
                                    contentDescription = null,
                                    tint = Color(0xFFA1A1AA),
                                    modifier = Modifier.size(48.dp),
                                )
                                Text(
                                    text = stringResource(R.string.artifacts_binary_hint),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = Color(0xFFA1A1AA),
                                )
                            }
                        }
                    }
                }

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 14.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    ZincCompactActionButton(
                        text = stringResource(R.string.artifacts_share),
                        icon = Icons.Rounded.Share,
                        enabled = !isSharing,
                        onClick = {
                            if (isSharing) return@ZincCompactActionButton
                            isSharing = true
                            scope.launch {
                                try {
                                    AttachmentHelper.shareArtifact(context, artifact, bytes)
                                        .onFailure { err ->
                                            dialogSnackbar.showSnackbar(err.message ?: shareErrText)
                                        }
                                } finally {
                                    isSharing = false
                                }
                            }
                        },
                        containerColor = Color(0xFFFAFAFA),
                        contentColor = Color(0xFF09090B),
                        modifier = Modifier.weight(1f),
                    )
                    ZincCompactActionButton(
                        text = stringResource(R.string.artifacts_save),
                        icon = Icons.Rounded.Download,
                        enabled = !isSaving,
                        onClick = {
                            if (isSaving) return@ZincCompactActionButton
                            isSaving = true
                            scope.launch {
                                try {
                                    AttachmentHelper.saveArtifactToDownloads(context, artifact, bytes)
                                        .onSuccess { path ->
                                            dialogSnackbar.showSnackbar(
                                                context.getString(R.string.artifacts_saved_ok, path),
                                            )
                                        }
                                        .onFailure { err ->
                                            dialogSnackbar.showSnackbar(err.message ?: saveErrText)
                                        }
                                } finally {
                                    isSaving = false
                                }
                            }
                        },
                        containerColor = Color(0xFF18181B),
                        borderColor = Color(0xFF27272A),
                        contentColor = Color(0xFFFAFAFA),
                        modifier = Modifier.weight(1f),
                    )
                }
                Spacer(modifier = Modifier.height(2.dp))
            }

            SnackbarHost(
                hostState = dialogSnackbar,
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = 72.dp),
            )
        }
    }
}
