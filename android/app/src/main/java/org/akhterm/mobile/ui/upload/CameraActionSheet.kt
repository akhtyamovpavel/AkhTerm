package org.akhterm.mobile.ui.upload

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.BugReport
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.akhterm.mobile.R
import org.akhterm.mobile.ui.components.TopBarActionButton
import org.akhterm.mobile.ui.components.tactileSurface
import org.akhterm.mobile.ui.theme.LocalAkhTermColors
import org.akhterm.mobile.ui.voice.VoicePromptController

data class PendingMediaDraft(
    val id: Long = System.nanoTime(),
    val prepared: PreparedUpload,
    val cleanupFile: java.io.File? = null,
)

private const val MAX_CUSTOM_PROMPT_CHARS = 1000

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CameraActionSheet(
    draft: PendingMediaDraft,
    voiceTextAppend: String?,
    onVoiceConsumed: () -> Unit,
    onRequestVoice: () -> Unit,
    onDismiss: () -> Unit,
    onSubmit: (prompt: String?, enter: Boolean) -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var customPrompt by rememberSaveable(draft.id) { mutableStateOf("") }

    LaunchedEffect(voiceTextAppend) {
        val spoken = voiceTextAppend?.trim()
        if (!spoken.isNullOrEmpty()) {
            customPrompt = VoicePromptController.appendSpokenPrompt(customPrompt, spoken)
                .take(MAX_CUSTOM_PROMPT_CHARS)
            onVoiceConsumed()
        }
    }

    var previewReady by rememberSaveable(draft.id) { mutableStateOf(false) }
    val previewBitmap by produceState<ImageBitmap?>(initialValue = null, key1 = draft.id) {
        value = withContext(Dispatchers.Default) {
            AttachmentHelper.decodeSampledBitmap(draft.prepared.bytes, maxDimension = 960)?.asImageBitmap()
        }
        previewReady = true
    }

    val fixPrompt = stringResource(R.string.camera_prompt_fix_error)
    val sketchPrompt = stringResource(R.string.camera_prompt_build_sketch)
    val explainPrompt = stringResource(R.string.camera_prompt_explain)

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.surface,
        contentColor = colors.textPrimary,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = stringResource(R.string.camera_action_title),
                        style = MaterialTheme.typography.titleMedium,
                        color = colors.textPrimary,
                    )
                    Text(
                        text = "${draft.prepared.fileName} · ${AttachmentHelper.formatByteSize(draft.prepared.bytes.size.toLong())}",
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.textMuted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(190.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(colors.terminalBackground)
                    .border(1.dp, colors.border, RoundedCornerShape(12.dp)),
                contentAlignment = Alignment.Center,
            ) {
                when {
                    previewBitmap != null -> Image(
                        bitmap = previewBitmap!!,
                        contentDescription = draft.prepared.fileName,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier.fillMaxWidth().height(190.dp),
                    )
                    !previewReady -> CircularProgressIndicator(
                        modifier = Modifier.size(22.dp),
                        strokeWidth = 2.dp,
                        color = colors.textPrimary,
                    )
                    else -> Icon(
                        imageVector = Icons.Rounded.Image,
                        contentDescription = null,
                        tint = colors.textMuted,
                        modifier = Modifier.size(40.dp),
                    )
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    CameraIntentButton(
                        icon = Icons.Rounded.BugReport,
                        label = stringResource(R.string.camera_intent_fix),
                        accent = colors.waiting,
                        highlighted = true,
                        modifier = Modifier.weight(1f),
                        onClick = { onSubmit(fixPrompt, true) },
                    )
                    CameraIntentButton(
                        icon = Icons.Rounded.AutoAwesome,
                        label = stringResource(R.string.camera_intent_sketch),
                        accent = colors.working,
                        highlighted = false,
                        modifier = Modifier.weight(1f),
                        onClick = { onSubmit(sketchPrompt, true) },
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    CameraIntentButton(
                        icon = Icons.Rounded.Description,
                        label = stringResource(R.string.camera_intent_explain),
                        accent = colors.done,
                        highlighted = false,
                        modifier = Modifier.weight(1f),
                        onClick = { onSubmit(explainPrompt, true) },
                    )
                    CameraIntentButton(
                        icon = Icons.Rounded.Link,
                        label = stringResource(R.string.camera_intent_attach_only),
                        accent = colors.textSecondary,
                        highlighted = false,
                        modifier = Modifier.weight(1f),
                        onClick = { onSubmit(null, false) },
                    )
                }
            }

            val composerShape = RoundedCornerShape(12.dp)
            val canSend = customPrompt.isNotBlank()
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(composerShape)
                    .background(colors.inputBg)
                    .border(1.dp, colors.border, composerShape)
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .padding(vertical = 6.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    if (customPrompt.isEmpty()) {
                        Text(
                            text = stringResource(R.string.camera_custom_prompt_hint),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.textMuted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    BasicTextField(
                        value = customPrompt,
                        onValueChange = { customPrompt = it.take(MAX_CUSTOM_PROMPT_CHARS) },
                        textStyle = MaterialTheme.typography.bodyMedium.copy(color = colors.textPrimary),
                        cursorBrush = SolidColor(colors.textPrimary),
                        maxLines = 3,
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                        keyboardActions = KeyboardActions(
                            onSend = {
                                if (canSend) onSubmit(customPrompt.trim(), true)
                            },
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                TopBarActionButton(
                    icon = Icons.Rounded.Mic,
                    contentDescription = stringResource(R.string.pane_voice_input),
                    onClick = onRequestVoice,
                )
                Box(
                    modifier = Modifier
                        .size(36.dp)
                        .tactileSurface(
                            shape = RoundedCornerShape(10.dp),
                            backgroundColor = if (canSend) colors.textPrimary else colors.surfaceElevated,
                            enabled = canSend,
                            onClick = { onSubmit(customPrompt.trim(), true) },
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
            Spacer(modifier = Modifier.height(6.dp))
        }
    }
}

@Composable
private fun CameraIntentButton(
    icon: ImageVector,
    label: String,
    accent: Color,
    highlighted: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(10.dp)
    Row(
        modifier = modifier
            .tactileSurface(
                shape = shape,
                backgroundColor = if (highlighted) accent.copy(alpha = 0.14f) else colors.surfaceElevated,
                borderColor = if (highlighted) accent.copy(alpha = 0.50f) else colors.border,
                onClick = onClick,
            )
            .padding(horizontal = 12.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = accent,
            modifier = Modifier.size(18.dp),
        )
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
            color = colors.textPrimary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
