package org.akhterm.mobile.ui.screens

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CameraAlt
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import kotlinx.coroutines.launch
import org.akhterm.mobile.R
import org.akhterm.mobile.data.network.ApiException
import org.akhterm.mobile.data.pairing.PairingPayload
import org.akhterm.mobile.data.pairing.QrPairingParser
import org.akhterm.mobile.data.repository.RemoteRepository
import org.akhterm.mobile.ui.components.ZincPrimaryButton
import org.akhterm.mobile.ui.components.ZincSecondaryButton
import org.akhterm.mobile.ui.components.ZincSegmentedTabs
import org.akhterm.mobile.ui.components.zincTextFieldColors
import org.akhterm.mobile.ui.theme.LocalAkhTermColors

@Composable
fun PairingScreen(
    repository: RemoteRepository,
    pendingDeepLinkPayload: PairingPayload?,
    onDeepLinkConsumed: () -> Unit,
    onPaired: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalAkhTermColors.current
    val scope = rememberCoroutineScope()

    var selectedTab by rememberSaveable { mutableIntStateOf(0) }
    var serverUrl by rememberSaveable { mutableStateOf("") }
    var pairingCode by rememberSaveable { mutableStateOf("") }
    var deviceName by rememberSaveable {
        mutableStateOf(
            listOfNotNull(Build.MANUFACTURER, Build.MODEL)
                .joinToString(" ")
                .trim()
                .ifBlank { "Android" },
        )
    }

    var isTesting by remember { mutableStateOf(false) }
    var isPairing by remember { mutableStateOf(false) }
    var feedbackSuccess by remember { mutableStateOf<String?>(null) }
    var feedbackError by remember { mutableStateOf<String?>(null) }

    var hasCameraPermission by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED,
        )
    }
    val cameraPermissionLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { granted ->
        hasCameraPermission = granted
    }

    fun executePair(targetUrl: String, targetCode: String) {
        val normalized = QrPairingParser.normalizeBaseUrl(targetUrl)
        if (normalized == null) {
            feedbackError = context.getString(R.string.pairing_error_invalid_url)
            feedbackSuccess = null
            return
        }
        val cleanCode = targetCode.trim()
        if (cleanCode.isEmpty()) {
            feedbackError = context.getString(R.string.pairing_error_empty_code)
            feedbackSuccess = null
            return
        }

        scope.launch {
            isPairing = true
            feedbackError = null
            feedbackSuccess = null
            val res = repository.pair(
                baseUrl = normalized,
                code = cleanCode,
                deviceName = deviceName.trim().ifBlank { "Android" },
            )
            isPairing = false
            res.onSuccess {
                onPaired()
            }.onFailure { err ->
                feedbackError = when {
                    err is ApiException && err.httpCode == 429 ->
                        context.getString(R.string.pairing_error_rate_limited)

                    err is ApiException && (err.httpCode == 401 || err.httpCode == 400) ->
                        context.getString(R.string.pairing_error_invalid_code)

                    else -> err.message ?: "Pairing failed"
                }
            }
        }
    }

    fun handleQrRaw(raw: String) {
        val parsed = QrPairingParser.parse(raw)
        if (parsed == null) {
            feedbackError = context.getString(R.string.pairing_qr_invalid)
            feedbackSuccess = null
            return
        }
        serverUrl = parsed.baseUrl
        pairingCode = parsed.code
        feedbackError = null
        feedbackSuccess = context.getString(
            R.string.pairing_qr_detected,
            parsed.hostName ?: parsed.baseUrl,
        )
        executePair(parsed.baseUrl, parsed.code)
    }

    LaunchedEffect(pendingDeepLinkPayload) {
        if (pendingDeepLinkPayload != null) {
            serverUrl = pendingDeepLinkPayload.baseUrl
            pairingCode = pendingDeepLinkPayload.code
            selectedTab = 1
            onDeepLinkConsumed()
            executePair(pendingDeepLinkPayload.baseUrl, pendingDeepLinkPayload.code)
        }
    }

    Scaffold(
        containerColor = colors.background,
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp, vertical = 20.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            // Architectural masthead
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(
                    modifier = Modifier
                        .size(40.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .background(colors.surfaceElevated)
                        .border(1.dp, colors.border, RoundedCornerShape(10.dp)),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Terminal,
                        contentDescription = null,
                        tint = colors.textPrimary,
                        modifier = Modifier.size(21.dp),
                    )
                }
                Text(
                    text = stringResource(R.string.pairing_title),
                    style = MaterialTheme.typography.headlineSmall,
                    color = colors.textPrimary,
                )
                Text(
                    text = stringResource(R.string.pairing_subtitle),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.textSecondary,
                )
            }

            ZincSegmentedTabs(
                labels = listOf(
                    stringResource(R.string.pairing_tab_qr),
                    stringResource(R.string.pairing_tab_manual),
                ),
                icons = listOf(Icons.Rounded.QrCodeScanner, Icons.Rounded.Edit),
                selectedIndex = selectedTab,
                onSelect = { selectedTab = it },
            )

            if (selectedTab == 0) {
                val qrShape = RoundedCornerShape(14.dp)
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(300.dp)
                        .clip(qrShape)
                        .background(colors.surface)
                        .border(1.dp, colors.border, qrShape),
                ) {
                    if (hasCameraPermission) {
                        QrScannerPreview(
                            enabled = !isPairing,
                            onQrDetected = ::handleQrRaw,
                            modifier = Modifier.fillMaxSize(),
                        )
                        Box(
                            modifier = Modifier
                                .align(Alignment.BottomCenter)
                                .fillMaxWidth()
                                .background(colors.background.copy(alpha = 0.82f))
                                .padding(horizontal = 14.dp, vertical = 10.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = stringResource(R.string.pairing_qr_hint),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.textPrimary,
                            )
                        }
                    } else {
                        Column(
                            modifier = Modifier
                                .fillMaxSize()
                                .padding(24.dp),
                            verticalArrangement = Arrangement.Center,
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.CameraAlt,
                                contentDescription = null,
                                tint = colors.textSecondary,
                                modifier = Modifier.size(32.dp),
                            )
                            Spacer(Modifier.height(12.dp))
                            Text(
                                text = stringResource(R.string.pairing_camera_title),
                                style = MaterialTheme.typography.titleMedium,
                                color = colors.textPrimary,
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                text = stringResource(R.string.pairing_camera_rationale),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.textSecondary,
                            )
                            Spacer(Modifier.height(16.dp))
                            ZincPrimaryButton(
                                text = stringResource(R.string.pairing_camera_grant),
                                onClick = {
                                    cameraPermissionLauncher.launch(Manifest.permission.CAMERA)
                                },
                            )
                        }
                    }
                }
            }

            // Connection form surface
            val formShape = RoundedCornerShape(14.dp)
            val fieldColors = zincTextFieldColors()
            val fieldShape = RoundedCornerShape(10.dp)

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(formShape)
                    .background(colors.surface)
                    .border(1.dp, colors.border, formShape)
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                OutlinedTextField(
                    value = serverUrl,
                    onValueChange = { serverUrl = it },
                    label = { Text(stringResource(R.string.pairing_url_label)) },
                    placeholder = { Text(stringResource(R.string.pairing_url_placeholder)) },
                    singleLine = true,
                    shape = fieldShape,
                    colors = fieldColors,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
                    modifier = Modifier.fillMaxWidth(),
                )

                OutlinedTextField(
                    value = pairingCode,
                    onValueChange = { pairingCode = it },
                    label = { Text(stringResource(R.string.pairing_code_label)) },
                    placeholder = { Text(stringResource(R.string.pairing_code_placeholder)) },
                    singleLine = true,
                    shape = fieldShape,
                    colors = fieldColors,
                    textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
                    modifier = Modifier.fillMaxWidth(),
                )

                OutlinedTextField(
                    value = deviceName,
                    onValueChange = { deviceName = it },
                    label = { Text(stringResource(R.string.pairing_device_name_label)) },
                    singleLine = true,
                    shape = fieldShape,
                    colors = fieldColors,
                    modifier = Modifier.fillMaxWidth(),
                )

                feedbackSuccess?.let { msg ->
                    FeedbackBanner(
                        accent = colors.done,
                        icon = Icons.Rounded.CheckCircle,
                        message = msg,
                    )
                }

                feedbackError?.let { msg ->
                    FeedbackBanner(
                        accent = colors.error,
                        icon = Icons.Rounded.ErrorOutline,
                        message = msg,
                    )
                }

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    ZincSecondaryButton(
                        text = stringResource(R.string.pairing_test_button),
                        loading = isTesting,
                        enabled = !isTesting && !isPairing,
                        onClick = {
                            val normalized = QrPairingParser.normalizeBaseUrl(serverUrl)
                            if (normalized == null) {
                                feedbackError = context.getString(R.string.pairing_error_invalid_url)
                                feedbackSuccess = null
                                return@ZincSecondaryButton
                            }
                            scope.launch {
                                isTesting = true
                                feedbackError = null
                                feedbackSuccess = null
                                val res = repository.testHealth(normalized)
                                isTesting = false
                                res.onSuccess { health ->
                                    feedbackSuccess = context.getString(
                                        R.string.pairing_health_ok,
                                        health.version,
                                        health.apiVersion,
                                    )
                                }.onFailure { err ->
                                    feedbackError = err.message ?: "Connection failed"
                                }
                            }
                        },
                        modifier = Modifier.weight(1f),
                    )

                    ZincPrimaryButton(
                        text = stringResource(R.string.pairing_pair_button),
                        loading = isPairing,
                        enabled = !isPairing && !isTesting,
                        onClick = { executePair(serverUrl, pairingCode) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }

            Text(
                text = stringResource(R.string.pairing_cleartext_hint),
                style = MaterialTheme.typography.bodySmall,
                color = colors.textMuted,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
        }
    }
}

@Composable
private fun FeedbackBanner(
    accent: Color,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    message: String,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(8.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .clip(shape)
            .background(accent.copy(alpha = 0.08f))
            .border(1.dp, accent.copy(alpha = 0.30f), shape),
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
                .padding(horizontal = 10.dp, vertical = 9.dp),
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
                text = message,
                style = MaterialTheme.typography.bodySmall,
                color = colors.textPrimary,
            )
        }
    }
}
