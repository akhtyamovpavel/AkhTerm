package org.akhterm.mobile.ui.screens

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.launch
import org.akhterm.mobile.R
import org.akhterm.mobile.data.model.ThemeMode
import org.akhterm.mobile.data.repository.RemoteRepository
import org.akhterm.mobile.data.storage.AppPreferences
import org.akhterm.mobile.service.RemoteMonitorService
import org.akhterm.mobile.ui.components.ConnectionStatusInline
import org.akhterm.mobile.ui.components.TopBarActionButton
import org.akhterm.mobile.ui.components.ZincCompactActionButton
import org.akhterm.mobile.ui.components.ZincPrimaryButton
import org.akhterm.mobile.ui.components.ZincSecondaryButton
import org.akhterm.mobile.ui.components.ZincSegmentedTabs
import org.akhterm.mobile.ui.components.zincSwitchColors
import org.akhterm.mobile.ui.theme.LocalAkhTermColors

@Composable
fun SettingsScreen(
    repository: RemoteRepository,
    preferences: AppPreferences,
    onBack: () -> Unit,
    onUnpaired: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalAkhTermColors.current
    val scope = rememberCoroutineScope()

    val credentials by repository.credentials.collectAsState()
    val status by repository.status.collectAsState()
    val connectionState by repository.connectionState.collectAsState()
    val themeMode by preferences.themeMode.collectAsState()
    val bgMonitorEnabled by preferences.backgroundMonitorEnabled.collectAsState()

    val lifecycleOwner = LocalLifecycleOwner.current
    var showUnpairDialog by remember { mutableStateOf(false) }
    var askedNotifOnce by remember { mutableStateOf(false) }

    fun checkNotifAllowed(): Boolean {
        val systemEnabled = NotificationManagerCompat.from(context).areNotificationsEnabled()
        if (!systemEnabled) return false
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS,
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }
    }

    var hasNotifPermission by remember { mutableStateOf(checkNotifAllowed()) }
    DisposableEffect(lifecycleOwner) {
        val obs = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                hasNotifPermission = checkNotifAllowed()
            }
        }
        lifecycleOwner.lifecycle.addObserver(obs)
        onDispose { lifecycleOwner.lifecycle.removeObserver(obs) }
    }
    val notifLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { granted ->
        askedNotifOnce = true
        hasNotifPermission = granted && NotificationManagerCompat.from(context).areNotificationsEnabled()
    }

    Scaffold(
        containerColor = colors.background,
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
                        .padding(horizontal = 10.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    TopBarActionButton(
                        icon = Icons.AutoMirrored.Rounded.ArrowBack,
                        contentDescription = stringResource(R.string.pane_back),
                        onClick = onBack,
                        tint = colors.textPrimary,
                    )
                    Text(
                        text = stringResource(R.string.settings_title),
                        style = MaterialTheme.typography.titleLarge,
                        color = colors.textPrimary,
                    )
                }
                HorizontalDivider(thickness = 1.dp, color = colors.border)
            }
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            // Paired desktop info
            SettingsGroup(title = stringResource(R.string.settings_host_section)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = stringResource(R.string.settings_host_name),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.textSecondary,
                    )
                    ConnectionStatusInline(
                        state = connectionState,
                        hostName = status?.hostName ?: credentials?.hostName,
                    )
                }
                HorizontalDivider(thickness = 1.dp, color = colors.border)
                KeyValueRow(
                    label = stringResource(R.string.settings_server_url),
                    value = credentials?.baseUrl ?: "-",
                    monospace = true,
                )
                HorizontalDivider(thickness = 1.dp, color = colors.border)
                KeyValueRow(
                    label = stringResource(R.string.settings_device_id),
                    value = credentials?.deviceId ?: "-",
                    monospace = true,
                )
                status?.version?.let { desktopVersion ->
                    HorizontalDivider(thickness = 1.dp, color = colors.border)
                    KeyValueRow(
                        label = stringResource(R.string.settings_desktop_version),
                        value = "v$desktopVersion (API v${status?.apiVersion ?: 1})",
                        monospace = true,
                    )
                }
            }

            // Background monitor & notifications
            SettingsGroup(title = stringResource(R.string.settings_monitor_section)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .padding(end = 12.dp),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Text(
                            text = stringResource(R.string.settings_monitor_toggle),
                            style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                            color = colors.textPrimary,
                        )
                        Text(
                            text = stringResource(R.string.settings_monitor_desc),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.textSecondary,
                        )
                    }
                    Switch(
                        checked = bgMonitorEnabled,
                        colors = zincSwitchColors(),
                        onCheckedChange = { enabled ->
                            preferences.setBackgroundMonitorEnabled(enabled)
                            if (enabled && credentials != null) {
                                RemoteMonitorService.start(context, reconnect = true)
                            } else {
                                RemoteMonitorService.stop(context)
                            }
                        },
                    )
                }

                HorizontalDivider(thickness = 1.dp, color = colors.border)

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            text = stringResource(R.string.settings_notifications_permission),
                            style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                            color = colors.textPrimary,
                        )
                        Text(
                            text = stringResource(
                                if (hasNotifPermission) {
                                    R.string.settings_notifications_granted
                                } else {
                                    R.string.settings_notifications_denied
                                },
                            ),
                            style = MaterialTheme.typography.bodySmall,
                            color = if (hasNotifPermission) colors.done else colors.waiting,
                        )
                    }
                    if (!hasNotifPermission) {
                        ZincCompactActionButton(
                            text = stringResource(R.string.inbox_notifications_enable),
                            onClick = {
                                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !askedNotifOnce) {
                                    notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                                } else {
                                    val intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).apply {
                                        putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                                    }
                                    runCatching { context.startActivity(intent) }
                                }
                            },
                            borderColor = colors.border,
                        )
                    }
                }
            }

            // Appearance selector
            SettingsGroup(title = stringResource(R.string.settings_theme_section)) {
                val modes = listOf(ThemeMode.SYSTEM, ThemeMode.DARK, ThemeMode.LIGHT)
                val labels = listOf(
                    stringResource(R.string.settings_theme_system),
                    stringResource(R.string.settings_theme_dark),
                    stringResource(R.string.settings_theme_light),
                )
                ZincSegmentedTabs(
                    labels = labels,
                    selectedIndex = modes.indexOf(themeMode).coerceAtLeast(0),
                    onSelect = { idx -> preferences.setThemeMode(modes[idx]) },
                )
            }

            // Device pairing / instant unpair
            SettingsGroup(title = stringResource(R.string.settings_danger_section)) {
                ZincSecondaryButton(
                    text = stringResource(R.string.settings_unpair_button),
                    onClick = { showUnpairDialog = true },
                    containerColor = colors.error.copy(alpha = 0.08f),
                    borderColor = colors.error.copy(alpha = 0.35f),
                    contentColor = colors.error,
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            Spacer(Modifier.height(16.dp))
        }
    }

    if (showUnpairDialog) {
        AlertDialog(
            onDismissRequest = { showUnpairDialog = false },
            containerColor = colors.surface,
            titleContentColor = colors.textPrimary,
            textContentColor = colors.textSecondary,
            title = {
                Text(
                    text = stringResource(R.string.settings_unpair_dialog_title),
                    style = MaterialTheme.typography.titleMedium,
                )
            },
            text = {
                Text(
                    text = stringResource(R.string.settings_unpair_dialog_body),
                    style = MaterialTheme.typography.bodyMedium,
                )
            },
            dismissButton = {
                TextButton(onClick = { showUnpairDialog = false }) {
                    Text(
                        text = stringResource(R.string.settings_cancel),
                        color = colors.textSecondary,
                    )
                }
            },
            confirmButton = {
                ZincPrimaryButton(
                    text = stringResource(R.string.settings_confirm_unpair),
                    containerColor = colors.error,
                    contentColor = Color.White,
                    onClick = {
                        showUnpairDialog = false
                        RemoteMonitorService.stop(context)
                        repository.unpair()
                        onUnpaired()
                    },
                )
            },
        )
    }
}

@Composable
private fun SettingsGroup(
    title: String,
    content: @Composable () -> Unit,
) {
    val colors = LocalAkhTermColors.current
    val shape = RoundedCornerShape(12.dp)
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            text = title,
            style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
            color = colors.textSecondary,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(shape)
                .background(colors.surface)
                .border(1.dp, colors.border, shape)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            content()
        }
    }
}

@Composable
private fun KeyValueRow(
    label: String,
    value: String,
    monospace: Boolean = false,
) {
    val colors = LocalAkhTermColors.current
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodySmall,
            color = colors.textMuted,
        )
        Text(
            text = value,
            style = MaterialTheme.typography.bodyMedium.copy(
                fontFamily = if (monospace) FontFamily.Monospace else FontFamily.SansSerif,
            ),
            color = colors.textPrimary,
        )
    }
}
