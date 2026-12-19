package org.akhterm.mobile.data.network

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.KSerializer
import kotlinx.serialization.encodeToString
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.sse.EventSource
import okhttp3.sse.EventSourceListener
import okhttp3.sse.EventSources
import org.akhterm.mobile.data.model.ApprovalAction
import org.akhterm.mobile.data.model.ApproveRequest
import org.akhterm.mobile.data.model.ApproveResponse
import org.akhterm.mobile.data.model.BroadcastRequest
import org.akhterm.mobile.data.model.BroadcastResponse
import org.akhterm.mobile.data.model.CheckpointsResponse
import org.akhterm.mobile.data.model.DevicesListResponse
import org.akhterm.mobile.data.model.DispatchRequest
import org.akhterm.mobile.data.model.DispatchResponse
import org.akhterm.mobile.data.model.ErrorResponse
import org.akhterm.mobile.data.model.FocusResponse
import org.akhterm.mobile.data.model.HealthResponse
import org.akhterm.mobile.data.model.HealthV2Response
import org.akhterm.mobile.data.model.PairRequest
import org.akhterm.mobile.data.model.PairResponse
import org.akhterm.mobile.data.model.PairedCredentials
import org.akhterm.mobile.data.model.PaneArtifactsResponse
import org.akhterm.mobile.data.model.PaneDiffResponse
import org.akhterm.mobile.data.model.PaneTailResponse
import org.akhterm.mobile.data.model.RemoteJson
import org.akhterm.mobile.data.model.RemoteStatusResponse
import org.akhterm.mobile.data.model.RevokeDeviceResponse
import org.akhterm.mobile.data.model.SendKeyRequest
import org.akhterm.mobile.data.model.SendKeyResponse
import org.akhterm.mobile.data.model.SendPromptRequest
import org.akhterm.mobile.data.model.SendPromptResponse
import org.akhterm.mobile.data.model.TuiKey
import org.akhterm.mobile.data.model.UndoCheckpointResponse
import org.akhterm.mobile.data.model.UnpairResponse
import org.akhterm.mobile.data.model.UploadFileResponse
import java.io.IOException
import java.util.concurrent.TimeUnit

class ApiException(
    val httpCode: Int,
    override val message: String,
) : IOException(message)

class RemoteApiClient(
    baseClient: OkHttpClient = defaultOkHttpClient(),
) {
    private val restClient: OkHttpClient = baseClient.newBuilder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .writeTimeout(15, TimeUnit.SECONDS)
        .callTimeout(25, TimeUnit.SECONDS)
        .build()

    private val unpairClient: OkHttpClient = baseClient.newBuilder()
        .connectTimeout(2, TimeUnit.SECONDS)
        .readTimeout(2, TimeUnit.SECONDS)
        .writeTimeout(2, TimeUnit.SECONDS)
        .callTimeout(3, TimeUnit.SECONDS)
        .retryOnConnectionFailure(false)
        .build()

    private val uploadClient: OkHttpClient = baseClient.newBuilder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .writeTimeout(60, TimeUnit.SECONDS)
        .callTimeout(90, TimeUnit.SECONDS)
        .build()

    // Server emits SSE heartbeats every 15s; 45s read timeout detects silently dead TCP links.
    private val sseClient: OkHttpClient = baseClient.newBuilder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(45, TimeUnit.SECONDS)
        .writeTimeout(15, TimeUnit.SECONDS)
        .retryOnConnectionFailure(true)
        .build()

    private val eventSourceFactory: EventSource.Factory = EventSources.createFactory(sseClient)

    suspend fun health(baseUrl: String): Result<HealthResponse> = executeRequest(
        { buildRequest(baseUrl, listOf("api", "v1", "health")) { get() } },
        HealthResponse.serializer(),
    )

    suspend fun pair(
        baseUrl: String,
        code: String,
        deviceName: String,
    ): Result<PairResponse> {
        val body = RemoteJson.encodeToString(
            PairRequest(code = code, deviceName = deviceName, platform = "android"),
        ).toRequestBody(JSON_MEDIA_TYPE)
        return executeRequest(
            { buildRequest(baseUrl, listOf("api", "v1", "pair")) { post(body) } },
            PairResponse.serializer(),
        )
    }

    suspend fun getStatus(creds: PairedCredentials): Result<RemoteStatusResponse> = executeRequest(
        { buildRequest(creds.baseUrl, listOf("api", "v1", "status"), token = creds.token) { get() } },
        RemoteStatusResponse.serializer(),
    )

    suspend fun getPaneTail(
        creds: PairedCredentials,
        paneId: String,
        lines: Int = 100,
    ): Result<PaneTailResponse> {
        val clamped = lines.coerceIn(1, 200)
        return executeRequest(
            {
                buildRequest(
                    creds.baseUrl,
                    listOf("api", "v1", "panes", paneId, "tail"),
                    query = mapOf("lines" to clamped.toString()),
                    token = creds.token,
                ) { get() }
            },
            PaneTailResponse.serializer(),
        )
    }

    suspend fun approve(
        creds: PairedCredentials,
        paneId: String,
        action: ApprovalAction,
        approvalId: String,
    ): Result<ApproveResponse> {
        val body = RemoteJson.encodeToString(ApproveRequest(approvalId, action))
            .toRequestBody(JSON_MEDIA_TYPE)
        return executeRequest(
            {
                buildRequest(
                    creds.baseUrl,
                    listOf("api", "v1", "panes", paneId, "approve"),
                    token = creds.token,
                ) { post(body) }
            },
            ApproveResponse.serializer(),
        )
    }

    suspend fun sendPrompt(
        creds: PairedCredentials,
        paneId: String,
        text: String,
        enter: Boolean = true,
    ): Result<SendPromptResponse> {
        val body = RemoteJson.encodeToString(SendPromptRequest(text = text, enter = enter))
            .toRequestBody(JSON_MEDIA_TYPE)
        return executeRequest(
            {
                buildRequest(
                    creds.baseUrl,
                    listOf("api", "v1", "panes", paneId, "send"),
                    token = creds.token,
                ) { post(body) }
            },
            SendPromptResponse.serializer(),
        )
    }

    suspend fun sendKey(
        creds: PairedCredentials,
        paneId: String,
        key: TuiKey,
    ): Result<SendKeyResponse> {
        val body = RemoteJson.encodeToString(SendKeyRequest(key = key))
            .toRequestBody(JSON_MEDIA_TYPE)
        return executeRequest(
            {
                buildRequest(
                    creds.baseUrl,
                    listOf("api", "v1", "panes", paneId, "key"),
                    token = creds.token,
                ) { post(body) }
            },
            SendKeyResponse.serializer(),
        )
    }

    suspend fun focusPane(
        creds: PairedCredentials,
        paneId: String,
    ): Result<FocusResponse> {
        val emptyBody = "".toRequestBody(null)
        return executeRequest(
            {
                buildRequest(
                    creds.baseUrl,
                    listOf("api", "v1", "panes", paneId, "focus"),
                    token = creds.token,
                ) { post(emptyBody) }
            },
            FocusResponse.serializer(),
        )
    }

    suspend fun unpair(creds: PairedCredentials): Result<UnpairResponse> {
        val emptyBody = "".toRequestBody(null)
        return executeRequest(
            {
                buildRequest(
                    creds.baseUrl,
                    listOf("api", "v1", "unpair"),
                    token = creds.token,
                ) { post(emptyBody) }
            },
            UnpairResponse.serializer(),
            client = unpairClient,
        )
    }

    suspend fun healthV2(baseUrl: String): Result<HealthV2Response> = executeRequest(
        { buildRequest(baseUrl, listOf("api", "v2", "health")) { get() } },
        HealthV2Response.serializer(),
    )

    suspend fun listDevices(creds: PairedCredentials): Result<DevicesListResponse> = executeRequest(
        { buildRequest(creds.baseUrl, listOf("api", "v2", "devices"), token = creds.token) { get() } },
        DevicesListResponse.serializer(),
    )

    suspend fun revokeDevice(creds: PairedCredentials, deviceId: String): Result<RevokeDeviceResponse> {
        val emptyBody = "".toRequestBody(null)
        return executeRequest(
            {
                buildRequest(creds.baseUrl, listOf("api", "v2", "devices", deviceId, "revoke"), token = creds.token) {
                    post(emptyBody)
                }
            },
            RevokeDeviceResponse.serializer(),
        )
    }

    suspend fun dispatchTask(creds: PairedCredentials, request: DispatchRequest): Result<DispatchResponse> {
        val body = RemoteJson.encodeToString(request).toRequestBody(JSON_MEDIA_TYPE)
        return executeRequest(
            { buildRequest(creds.baseUrl, listOf("api", "v2", "dispatch"), token = creds.token) { post(body) } },
            DispatchResponse.serializer(),
        )
    }

    suspend fun broadcastPrompt(creds: PairedCredentials, request: BroadcastRequest): Result<BroadcastResponse> {
        val body = RemoteJson.encodeToString(request).toRequestBody(JSON_MEDIA_TYPE)
        return executeRequest(
            { buildRequest(creds.baseUrl, listOf("api", "v2", "broadcast"), token = creds.token) { post(body) } },
            BroadcastResponse.serializer(),
        )
    }

    suspend fun getPaneDiff(creds: PairedCredentials, paneId: String): Result<PaneDiffResponse> = executeRequest(
        { buildRequest(creds.baseUrl, listOf("api", "v2", "panes", paneId, "diff"), token = creds.token) { get() } },
        PaneDiffResponse.serializer(),
    )

    suspend fun getPaneCheckpoints(creds: PairedCredentials, paneId: String): Result<CheckpointsResponse> = executeRequest(
        { buildRequest(creds.baseUrl, listOf("api", "v2", "panes", paneId, "checkpoints"), token = creds.token) { get() } },
        CheckpointsResponse.serializer(),
    )

    suspend fun undoPaneCheckpoint(creds: PairedCredentials, paneId: String): Result<UndoCheckpointResponse> {
        val emptyBody = "".toRequestBody(null)
        return executeRequest(
            {
                buildRequest(creds.baseUrl, listOf("api", "v2", "panes", paneId, "checkpoints", "undo"), token = creds.token) {
                    post(emptyBody)
                }
            },
            UndoCheckpointResponse.serializer(),
        )
    }

    suspend fun uploadPaneFile(
        creds: PairedCredentials,
        paneId: String,
        fileName: String,
        mimeType: String?,
        bytes: ByteArray,
        insert: Boolean = true,
        enter: Boolean = false,
        prompt: String? = null,
    ): Result<UploadFileResponse> {
        if (bytes.isEmpty()) {
            return Result.failure(IOException("Cannot upload empty file"))
        }
        if (bytes.size > MAX_UPLOAD_BYTES) {
            return Result.failure(IOException("File exceeds 25 MB limit"))
        }
        val mediaType = mimeType?.toMediaTypeOrNull() ?: OCTET_STREAM_MEDIA_TYPE
        val body = bytes.toRequestBody(mediaType)
        val trimmedPrompt = prompt?.trim()?.takeIf { it.isNotEmpty() }
        val query = linkedMapOf(
            "filename" to fileName,
            "insert" to if (insert) "1" else "0",
            "enter" to if (enter) "1" else "0",
        )
        if (trimmedPrompt != null) {
            query["prompt"] = trimmedPrompt
        }
        return executeRequest(
            {
                buildRequest(
                    creds.baseUrl,
                    listOf("api", "v2", "panes", paneId, "upload"),
                    query = query,
                    token = creds.token,
                ) {
                    header("X-Filename", fileName.replace(Regex("[^\\x20-\\x7E]"), "_"))
                    post(body)
                }
            },
            UploadFileResponse.serializer(),
            client = uploadClient,
        )
    }

    suspend fun getPaneArtifacts(
        creds: PairedCredentials,
        paneId: String,
    ): Result<PaneArtifactsResponse> = executeRequest(
        { buildRequest(creds.baseUrl, listOf("api", "v2", "panes", paneId, "artifacts"), token = creds.token) { get() } },
        PaneArtifactsResponse.serializer(),
    )

    suspend fun downloadPaneArtifact(
        creds: PairedCredentials,
        paneId: String,
        artifactId: String,
    ): Result<ByteArray> = withContext(Dispatchers.IO) {
        try {
            val request = buildRequest(
                creds.baseUrl,
                listOf("api", "v2", "panes", paneId, "artifacts", artifactId),
                token = creds.token,
            ) {
                header("Accept", "*/*")
                get()
            }
            uploadClient.newCall(request).execute().use { response ->
                if (!response.isSuccessful) {
                    val raw = response.body?.string().orEmpty()
                    val msg = try {
                        RemoteJson.decodeFromString(ErrorResponse.serializer(), raw).error
                    } catch (_: Exception) {
                        raw.take(200).ifBlank { "HTTP ${response.code}" }
                    }
                    return@withContext Result.failure(ApiException(response.code, msg))
                }
                val stream = response.body?.byteStream()
                    ?: return@withContext Result.failure(IOException("Empty artifact response"))
                val out = java.io.ByteArrayOutputStream()
                val buf = ByteArray(16 * 1024)
                var total = 0
                while (true) {
                    val n = stream.read(buf)
                    if (n <= 0) break
                    total += n
                    if (total > MAX_UPLOAD_BYTES) {
                        return@withContext Result.failure(IOException("Artifact exceeds 25 MB limit"))
                    }
                    out.write(buf, 0, n)
                }
                Result.success(out.toByteArray())
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    fun openEventStream(
        creds: PairedCredentials,
        paneId: String? = null,
        lastEventId: Long? = null,
        listener: EventSourceListener,
    ): EventSource? = runCatching {
        val query = if (paneId.isNullOrBlank()) emptyMap() else mapOf("pane_id" to paneId)
        val request = buildRequest(
            creds.baseUrl,
            listOf("api", "v2", "events"),
            query = query,
            token = creds.token,
        ) {
            header("Accept", "text/event-stream")
            header("Cache-Control", "no-cache")
            if (lastEventId != null && lastEventId > 0L) {
                header("Last-Event-ID", lastEventId.toString())
            }
            get()
        }
        eventSourceFactory.newEventSource(request, listener)
    }.getOrNull()

    private fun buildRequest(
        baseUrl: String,
        segments: List<String>,
        query: Map<String, String> = emptyMap(),
        token: String? = null,
        configure: Request.Builder.() -> Unit,
    ): Request {
        val httpUrl = resolveUrl(baseUrl, segments, query)
        return Request.Builder()
            .url(httpUrl)
            .apply {
                header("Accept", "application/json")
                if (!token.isNullOrBlank()) {
                    header("Authorization", "Bearer $token")
                }
                configure()
            }
            .build()
    }

    private fun resolveUrl(
        baseUrl: String,
        segments: List<String>,
        query: Map<String, String>,
    ): HttpUrl {
        val parsed = baseUrl.trimEnd('/').toHttpUrlOrNull()
            ?: throw IOException("Invalid server URL: $baseUrl")
        val builder = parsed.newBuilder()
        for (segment in segments) {
            builder.addPathSegment(segment)
        }
        for ((k, v) in query) {
            builder.addQueryParameter(k, v)
        }
        return builder.build()
    }

    private suspend fun <T> executeRequest(
        requestBuilder: () -> Request,
        serializer: KSerializer<T>,
        client: OkHttpClient = restClient,
    ): Result<T> = withContext(Dispatchers.IO) {
        try {
            val request = requestBuilder()
            client.newCall(request).execute().use { response ->
                val rawBody = response.body?.string().orEmpty()
                if (!response.isSuccessful) {
                    val serverError = try {
                        RemoteJson.decodeFromString(ErrorResponse.serializer(), rawBody).error
                    } catch (_: Exception) {
                        rawBody.take(200).ifBlank { "HTTP ${response.code}" }
                    }
                    return@withContext Result.failure(ApiException(response.code, serverError))
                }
                val parsed = RemoteJson.decodeFromString(serializer, rawBody)
                Result.success(parsed)
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    companion object {
        const val MAX_UPLOAD_BYTES: Int = 25 * 1024 * 1024
        private val JSON_MEDIA_TYPE = "application/json; charset=utf-8".toMediaType()
        private val OCTET_STREAM_MEDIA_TYPE = "application/octet-stream".toMediaType()

        fun defaultOkHttpClient(): OkHttpClient {
            val cleartextGuard = PrivateNetworkCleartextInterceptor()
            return OkHttpClient.Builder()
                .followSslRedirects(false)
                .addInterceptor(cleartextGuard)
                .addNetworkInterceptor(cleartextGuard)
                .build()
        }
    }
}
