package org.akhterm.mobile.data.repository

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import okhttp3.Response
import okhttp3.sse.EventSource
import okhttp3.sse.EventSourceListener
import org.akhterm.mobile.data.model.ApprovalAction
import org.akhterm.mobile.data.model.ApproveResponse
import org.akhterm.mobile.data.model.BroadcastRequest
import org.akhterm.mobile.data.model.BroadcastResponse
import org.akhterm.mobile.data.model.CheckpointsResponse
import org.akhterm.mobile.data.model.ConnectionState
import org.akhterm.mobile.data.model.DevicesListResponse
import org.akhterm.mobile.data.model.DispatchRequest
import org.akhterm.mobile.data.model.DispatchResponse
import org.akhterm.mobile.data.model.FocusResponse
import org.akhterm.mobile.data.model.HealthResponse
import org.akhterm.mobile.data.model.HealthV2Response
import org.akhterm.mobile.data.model.PairResponse
import org.akhterm.mobile.data.model.PairedCredentials
import org.akhterm.mobile.data.model.PaneArtifactsResponse
import org.akhterm.mobile.data.model.PaneDiffResponse
import org.akhterm.mobile.data.model.PaneTailResponse
import org.akhterm.mobile.data.model.RemoteJson
import org.akhterm.mobile.data.model.RemoteStatusResponse
import org.akhterm.mobile.data.model.RevokeDeviceResponse
import org.akhterm.mobile.data.model.SendKeyResponse
import org.akhterm.mobile.data.model.SendPromptResponse
import org.akhterm.mobile.data.model.TuiKey
import org.akhterm.mobile.data.model.UndoCheckpointResponse
import org.akhterm.mobile.data.model.UploadFileResponse
import org.akhterm.mobile.data.network.ApiException
import org.akhterm.mobile.data.network.RemoteApiClient
import org.akhterm.mobile.data.storage.SecureTokenStore
import java.util.concurrent.ConcurrentHashMap

class RemoteRepository(
    private val apiClient: RemoteApiClient,
    private val tokenStore: SecureTokenStore,
) {
    private val backgroundScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _credentials = MutableStateFlow(tokenStore.load())
    val credentials: StateFlow<PairedCredentials?> = _credentials.asStateFlow()

    private val _profiles = MutableStateFlow(tokenStore.loadProfiles())
    val profiles: StateFlow<List<PairedCredentials>> = _profiles.asStateFlow()

    @Volatile
    private var lastGlobalEventId: Long? = null
    private val lastPaneEventIds = ConcurrentHashMap<String, Long>()

    private val _connectionState = MutableStateFlow(ConnectionState.DISCONNECTED)
    val connectionState: StateFlow<ConnectionState> = _connectionState.asStateFlow()

    private val _status = MutableStateFlow<RemoteStatusResponse?>(null)
    val status: StateFlow<RemoteStatusResponse?> = _status.asStateFlow()

    private val _lastError = MutableStateFlow<String?>(null)
    val lastError: StateFlow<String?> = _lastError.asStateFlow()

    private val _lastUpdatedMillis = MutableStateFlow<Long?>(null)
    val lastUpdatedMillis: StateFlow<Long?> = _lastUpdatedMillis.asStateFlow()

    suspend fun testHealth(baseUrl: String): Result<HealthResponse> = apiClient.health(baseUrl)

    suspend fun testHealthV2(baseUrl: String): Result<HealthV2Response> = apiClient.healthV2(baseUrl)

    suspend fun pair(
        baseUrl: String,
        code: String,
        deviceName: String,
    ): Result<PairResponse> {
        val result = apiClient.pair(baseUrl, code, deviceName)
        result.onSuccess { response ->
            val creds = PairedCredentials(
                baseUrl = baseUrl,
                deviceId = response.deviceId,
                token = response.token,
                hostName = response.hostName,
                scope = response.scope,
            )
            tokenStore.saveProfile(creds)
            _credentials.value = creds
            _profiles.value = tokenStore.loadProfiles()
            _status.value = null
            lastGlobalEventId = null
            lastPaneEventIds.clear()
            _connectionState.value = ConnectionState.CONNECTING
            _lastError.value = null
            refreshStatus()
        }
        return result
    }

    suspend fun refreshStatus(): Result<RemoteStatusResponse> {
        val creds = _credentials.value
            ?: return Result.failure(IllegalStateException("Not paired"))
        val result = apiClient.getStatus(creds)
        result.onSuccess { snapshot ->
            updateFromSnapshot(snapshot)
        }.onFailure { err ->
            if (err is ApiException && err.httpCode == 401) {
                _connectionState.value = ConnectionState.UNAUTHORIZED
            } else if (_connectionState.value != ConnectionState.CONNECTED) {
                _connectionState.value = ConnectionState.ERROR
            }
            _lastError.value = err.message
        }
        return result
    }

    suspend fun getPaneTail(paneId: String, lines: Int = 100): Result<PaneTailResponse> {
        val creds = _credentials.value
            ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.getPaneTail(creds, paneId, lines)
    }

    suspend fun approve(paneId: String, action: ApprovalAction, approvalId: String?): Result<ApproveResponse> {
        if (approvalId.isNullOrEmpty()) {
            return Result.failure(IllegalStateException("Missing approval ID. Update AkhTerm Desktop and refresh."))
        }
        val creds = _credentials.value
            ?: return Result.failure(IllegalStateException("Not paired"))
        val result = apiClient.approve(creds, paneId, action, approvalId)
        if (result.isSuccess) {
            refreshStatus()
        }
        return result
    }

    suspend fun sendPrompt(
        paneId: String,
        text: String,
        enter: Boolean = true,
    ): Result<SendPromptResponse> {
        val creds = _credentials.value
            ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.sendPrompt(creds, paneId, text, enter)
    }

    suspend fun sendKey(paneId: String, key: TuiKey): Result<SendKeyResponse> {
        val creds = _credentials.value
            ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.sendKey(creds, paneId, key)
    }

    suspend fun focusPane(paneId: String): Result<FocusResponse> {
        val creds = _credentials.value
            ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.focusPane(creds, paneId)
    }

    fun unpair(): Result<Unit> {
        val creds = _credentials.value
        clearLocalCredentials()
        if (creds != null) {
            // Fire-and-forget remote revoke so unreachable desktop IPs never stall UI navigation.
            backgroundScope.launch {
                runCatching { apiClient.unpair(creds) }
            }
        }
        return Result.success(Unit)
    }

    fun clearLocalCredentials() {
        tokenStore.clear()
        _credentials.value = null
        _profiles.value = emptyList()
        _status.value = null
        _connectionState.value = ConnectionState.DISCONNECTED
        _lastError.value = null
        _lastUpdatedMillis.value = null
        lastGlobalEventId = null
        lastPaneEventIds.clear()
    }

    fun switchProfile(deviceId: String): PairedCredentials? {
        val next = tokenStore.selectProfile(deviceId) ?: return null
        _credentials.value = next
        _profiles.value = tokenStore.loadProfiles()
        _status.value = null
        lastGlobalEventId = null
        lastPaneEventIds.clear()
        _connectionState.value = ConnectionState.CONNECTING
        return next
    }

    fun removeProfile(deviceId: String): PairedCredentials? {
        val next = tokenStore.removeProfile(deviceId)
        _credentials.value = next
        _profiles.value = tokenStore.loadProfiles()
        _status.value = null
        lastGlobalEventId = null
        lastPaneEventIds.clear()
        _connectionState.value = if (next == null) ConnectionState.DISCONNECTED else ConnectionState.CONNECTING
        return next
    }

    suspend fun listDevices(): Result<DevicesListResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.listDevices(creds)
    }

    suspend fun revokeDevice(deviceId: String): Result<RevokeDeviceResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.revokeDevice(creds, deviceId)
    }

    suspend fun dispatchTask(
        agent: String,
        prompt: String,
        title: String = "",
        worktree: Boolean = true,
    ): Result<DispatchResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.dispatchTask(creds, DispatchRequest(agent = agent, prompt = prompt, title = title, worktree = worktree))
    }

    suspend fun broadcastPrompt(prompt: String, filterAgent: String? = null): Result<BroadcastResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.broadcastPrompt(creds, BroadcastRequest(prompt = prompt, agent = filterAgent))
    }

    suspend fun getPaneDiff(paneId: String): Result<PaneDiffResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.getPaneDiff(creds, paneId)
    }

    suspend fun getPaneCheckpoints(paneId: String): Result<CheckpointsResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.getPaneCheckpoints(creds, paneId)
    }

    suspend fun undoPaneCheckpoint(paneId: String): Result<UndoCheckpointResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.undoPaneCheckpoint(creds, paneId)
    }

    suspend fun uploadPaneFile(
        paneId: String,
        fileName: String,
        mimeType: String?,
        bytes: ByteArray,
        insert: Boolean = true,
        enter: Boolean = false,
        prompt: String? = null,
    ): Result<UploadFileResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.uploadPaneFile(creds, paneId, fileName, mimeType, bytes, insert, enter, prompt)
    }

    suspend fun getPaneArtifacts(paneId: String): Result<PaneArtifactsResponse> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.getPaneArtifacts(creds, paneId)
    }

    suspend fun downloadPaneArtifact(paneId: String, artifactId: String): Result<ByteArray> {
        val creds = _credentials.value ?: return Result.failure(IllegalStateException("Not paired"))
        return apiClient.downloadPaneArtifact(creds, paneId, artifactId)
    }

    fun openGlobalEventStream(listener: EventSourceListener): EventSource? {
        val creds = _credentials.value ?: return null
        val tracking = object : EventSourceListener() {
            override fun onOpen(eventSource: EventSource, response: Response) {
                listener.onOpen(eventSource, response)
            }

            override fun onEvent(eventSource: EventSource, id: String?, type: String?, data: String) {
                id?.toLongOrNull()?.let { lastGlobalEventId = it }
                listener.onEvent(eventSource, id, type, data)
            }

            override fun onClosed(eventSource: EventSource) {
                listener.onClosed(eventSource)
            }

            override fun onFailure(eventSource: EventSource, t: Throwable?, response: Response?) {
                listener.onFailure(eventSource, t, response)
            }
        }
        return apiClient.openEventStream(
            creds = creds,
            paneId = null,
            lastEventId = lastGlobalEventId,
            listener = tracking,
        )
    }

    fun openPaneTailStream(
        paneId: String,
        onTail: (PaneTailResponse) -> Unit,
        onSnapshot: (RemoteStatusResponse) -> Unit = { updateFromSnapshot(it) },
        onError: (Throwable?, Int?) -> Unit = { _, _ -> },
    ): EventSource? {
        val creds = _credentials.value ?: return null
        return apiClient.openEventStream(
            creds = creds,
            paneId = paneId,
            lastEventId = lastPaneEventIds[paneId],
            listener = object : EventSourceListener() {
                override fun onEvent(
                    eventSource: EventSource,
                    id: String?,
                    type: String?,
                    data: String,
                ) {
                    id?.toLongOrNull()?.let { lastPaneEventIds[paneId] = it }
                    when (type) {
                        "pane_tail" -> runCatching {
                            RemoteJson.decodeFromString(PaneTailResponse.serializer(), data)
                        }.onSuccess(onTail)

                        "snapshot" -> runCatching {
                            RemoteJson.decodeFromString(RemoteStatusResponse.serializer(), data)
                        }.onSuccess(onSnapshot)
                    }
                }

                override fun onClosed(eventSource: EventSource) {
                    onError(null, null)
                }

                override fun onFailure(
                    eventSource: EventSource,
                    t: Throwable?,
                    response: Response?,
                ) {
                    onError(t, response?.code)
                }
            },
        )
    }

    fun updateFromSnapshot(snapshot: RemoteStatusResponse) {
        _status.value = snapshot
        _connectionState.value = ConnectionState.CONNECTED
        _lastError.value = null
        _lastUpdatedMillis.value = System.currentTimeMillis()
    }

    fun updateConnectionState(state: ConnectionState, errorMessage: String? = null) {
        _connectionState.value = state
        if (errorMessage != null) {
            _lastError.value = errorMessage
        } else if (state == ConnectionState.CONNECTED) {
            _lastError.value = null
        }
    }
}
