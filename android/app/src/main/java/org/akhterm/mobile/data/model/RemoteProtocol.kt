package org.akhterm.mobile.data.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

val RemoteJson: Json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
    explicitNulls = false
}

@Serializable
data class ErrorResponse(
    val error: String,
)

@Serializable
data class HealthResponse(
    val ok: Boolean,
    @SerialName("api_version") val apiVersion: Int,
    val version: String,
)

@Serializable
data class PairRequest(
    val code: String,
    @SerialName("device_name") val deviceName: String,
    val platform: String = "android",
    val scope: String = "full",
)

@Serializable
data class PairResponse(
    @SerialName("device_id") val deviceId: String,
    val scope: String = "full",
    val token: String,
    @SerialName("host_name") val hostName: String,
    @SerialName("akhterm_version") val akhtermVersion: String,
    @SerialName("api_version") val apiVersion: Int,
)

@Serializable
enum class PaneState {
    @SerialName("waiting")
    WAITING,

    @SerialName("working")
    WORKING,

    @SerialName("done")
    DONE,

    @SerialName("idle")
    IDLE,

    @SerialName("error")
    ERROR,
}

@Serializable
enum class ApprovalKind {
    @SerialName("yes_no")
    YES_NO,

    @SerialName("tui_menu")
    TUI_MENU,

    @SerialName("enter_confirm")
    ENTER_CONFIRM,
}

@Serializable
enum class ApprovalAction {
    @SerialName("yes")
    YES,

    @SerialName("yes_save")
    YES_SAVE,

    @SerialName("no")
    NO,

    @SerialName("enter")
    ENTER,
}

@Serializable
enum class TuiKey {
    @SerialName("enter")
    ENTER,

    @SerialName("esc")
    ESC,

    @SerialName("up")
    UP,

    @SerialName("down")
    DOWN,

    @SerialName("tab")
    TAB,

    @SerialName("ctrl_c")
    CTRL_C,

    @SerialName("1")
    KEY_1,

    @SerialName("2")
    KEY_2,

    @SerialName("3")
    KEY_3,
}

@Serializable
data class RemotePaneSummary(
    @SerialName("pane_id") val paneId: String,
    @SerialName("tab_id") val tabId: Long,
    @SerialName("tab_title") val tabTitle: String,
    @SerialName("active_tab") val activeTab: Boolean,
    @SerialName("focused_pane") val focusedPane: Boolean,
    val agent: String,
    @SerialName("repo_name") val repoName: String,
    @SerialName("branch_badge") val branchBadge: String = "",
    @SerialName("is_worktree") val isWorktree: Boolean = false,
    @SerialName("ssh_host") val sshHost: String? = null,
    val state: PaneState,
    @SerialName("elapsed_secs") val elapsedSecs: Long? = null,
    @SerialName("last_activity_unix") val lastActivityUnix: Long? = null,
    @SerialName("context_badge") val contextBadge: String? = null,
    val unread: Boolean = false,
    @SerialName("preview_lines") val previewLines: List<String> = emptyList(),
    @SerialName("approval_snippet") val approvalSnippet: String? = null,
    @SerialName("approval_id") val approvalId: String? = null,
    @SerialName("approval_kind") val approvalKind: ApprovalKind? = null,
)

@Serializable
data class RemoteStatusResponse(
    @SerialName("api_version") val apiVersion: Int,
    val version: String,
    @SerialName("host_name") val hostName: String,
    @SerialName("desktop_focused") val desktopFocused: Boolean,
    @SerialName("mute_when_focused") val muteWhenFocused: Boolean,
    @SerialName("active_tab_id") val activeTabId: Long? = null,
    val panes: List<RemotePaneSummary> = emptyList(),
)

@Serializable
data class PaneTailResponse(
    @SerialName("pane_id") val paneId: String,
    val seq: Long,
    val state: PaneState,
    @SerialName("approval_snippet") val approvalSnippet: String? = null,
    @SerialName("approval_id") val approvalId: String? = null,
    @SerialName("approval_kind") val approvalKind: ApprovalKind? = null,
    val lines: List<String> = emptyList(),
)

@Serializable
data class AlertEvent(
    @SerialName("event_id") val eventId: String,
    @SerialName("pane_id") val paneId: String,
    @SerialName("tab_title") val tabTitle: String,
    val agent: String,
    @SerialName("repo_name") val repoName: String,
    val state: PaneState,
    val title: String,
    val body: String,
    @SerialName("approval_id") val approvalId: String? = null,
    @SerialName("approval_kind") val approvalKind: ApprovalKind? = null,
    @SerialName("desktop_focused") val desktopFocused: Boolean,
    @SerialName("should_notify") val shouldNotify: Boolean,
)

@Serializable
data class HeartbeatEvent(
    val ts: Long,
)

@Serializable
data class ApproveRequest(
    @SerialName("approval_id") val approvalId: String,
    val action: ApprovalAction,
)

@Serializable
data class ApproveResponse(
    val ok: Boolean,
    @SerialName("pane_id") val paneId: String,
    val action: ApprovalAction,
)

@Serializable
data class SendPromptRequest(
    val text: String,
    val enter: Boolean = true,
)

@Serializable
data class SendPromptResponse(
    val ok: Boolean,
    @SerialName("pane_id") val paneId: String,
    @SerialName("bytes_sent") val bytesSent: Int,
)

@Serializable
data class SendKeyRequest(
    val key: TuiKey,
)

@Serializable
data class SendKeyResponse(
    val ok: Boolean,
    @SerialName("pane_id") val paneId: String,
    val key: TuiKey,
)

@Serializable
data class FocusResponse(
    val ok: Boolean,
    @SerialName("pane_id") val paneId: String,
)

@Serializable
data class UnpairResponse(
    val ok: Boolean,
)

@Serializable
data class HealthV2Response(
    val ok: Boolean,
    @SerialName("api_version") val apiVersion: Int,
    @SerialName("supported_versions") val supportedVersions: List<Int> = emptyList(),
    val capabilities: List<String> = emptyList(),
    val version: String,
)

@Serializable
data class PairedDeviceInfo(
    @SerialName("device_id") val deviceId: String,
    @SerialName("device_name") val deviceName: String,
    val platform: String = "android",
    val scope: String = "full",
    @SerialName("created_unix") val createdUnix: Long = 0,
    @SerialName("last_seen_unix") val lastSeenUnix: Long = 0,
    @SerialName("is_current") val isCurrent: Boolean = false,
)

@Serializable
data class DevicesListResponse(
    val devices: List<PairedDeviceInfo> = emptyList(),
)

@Serializable
data class RevokeDeviceResponse(
    val ok: Boolean,
    val revoked: Boolean,
    @SerialName("device_id") val deviceId: String,
)

@Serializable
data class DispatchRequest(
    val agent: String = "claude",
    val prompt: String,
    val title: String = "",
    val worktree: Boolean = true,
)

@Serializable
data class DispatchResponse(
    val ok: Boolean,
    val agent: String,
    val slug: String,
    val worktree: Boolean,
)

@Serializable
data class BroadcastRequest(
    val prompt: String,
    val agent: String? = null,
)

@Serializable
data class BroadcastResponse(
    val ok: Boolean,
    @SerialName("delivered_count") val deliveredCount: Int,
    @SerialName("pane_ids") val paneIds: List<String> = emptyList(),
)

@Serializable
data class PaneDiffResponse(
    @SerialName("pane_id") val paneId: String,
    @SerialName("repo_root") val repoRoot: String = "",
    val branch: String = "",
    val diff: String = "",
    val truncated: Boolean = false,
    val files: List<String> = emptyList(),
)

@Serializable
data class CheckpointInfo(
    @SerialName("ref_name") val refName: String,
    val sha: String,
    @SerialName("short_sha") val shortSha: String,
    @SerialName("timestamp_ms") val timestampMs: Long = 0,
    val seq: Long = 0,
    val label: String = "",
    @SerialName("stat_summary") val statSummary: String = "",
)

@Serializable
data class CheckpointsResponse(
    @SerialName("pane_id") val paneId: String,
    @SerialName("repo_root") val repoRoot: String = "",
    val checkpoints: List<CheckpointInfo> = emptyList(),
)

@Serializable
data class UndoCheckpointResponse(
    val ok: Boolean,
    @SerialName("pane_id") val paneId: String,
    @SerialName("restored_ref") val restoredRef: String,
    @SerialName("short_sha") val shortSha: String,
    @SerialName("safety_ref") val safetyRef: String? = null,
)

@Serializable
data class UploadFileResponse(
    val ok: Boolean,
    @SerialName("pane_id") val paneId: String,
    val path: String,
    val filename: String = "",
    val bytes: Long = 0,
    val inserted: Boolean = true,
    @SerialName("prompt_sent") val promptSent: Boolean = false,
    @SerialName("remote_host") val remoteHost: String? = null,
)

@Serializable
data class PaneArtifactInfo(
    val id: String,
    val name: String,
    @SerialName("rel_path") val relPath: String = "",
    val mime: String = "application/octet-stream",
    val bytes: Long = 0,
    @SerialName("mtime_unix") val mtimeUnix: Long = 0,
    @SerialName("is_image") val isImage: Boolean = false,
    val source: String = "workspace",
)

@Serializable
data class PaneArtifactsResponse(
    val ok: Boolean = true,
    @SerialName("pane_id") val paneId: String = "",
    val artifacts: List<PaneArtifactInfo> = emptyList(),
)

@Serializable
data class PairedCredentials(
    val baseUrl: String,
    val deviceId: String,
    val token: String,
    val hostName: String,
    val scope: String = "full",
)

enum class ConnectionState {
    DISCONNECTED,
    CONNECTING,
    CONNECTED,
    RECONNECTING,
    UNAUTHORIZED,
    ERROR,
}

enum class ThemeMode {
    SYSTEM,
    DARK,
    LIGHT,
}
