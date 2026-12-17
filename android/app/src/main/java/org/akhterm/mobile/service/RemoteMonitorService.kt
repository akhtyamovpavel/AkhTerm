package org.akhterm.mobile.service

import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.os.Build
import android.os.IBinder
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import okhttp3.Response
import okhttp3.sse.EventSource
import okhttp3.sse.EventSourceListener
import org.akhterm.mobile.AkhTermApp
import org.akhterm.mobile.data.model.AlertEvent
import org.akhterm.mobile.data.model.ConnectionState
import org.akhterm.mobile.data.model.HeartbeatEvent
import org.akhterm.mobile.data.model.PaneState
import org.akhterm.mobile.data.model.RemoteJson
import org.akhterm.mobile.data.model.RemoteStatusResponse
import java.util.Collections
import java.util.LinkedHashSet
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

class RemoteMonitorService : Service() {
    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val connectionLock = Any()
    private val activeEventSource = AtomicReference<EventSource?>(null)
    private val reconnectAttempt = AtomicInteger(0)
    private var reconnectJob: Job? = null
    @Volatile
    private var connectionGen: Long = 0L
    @Volatile
    private var destroyed: Boolean = false
    @Volatile
    private var activeCredsKey: String? = null
    @Volatile
    private var hasNetwork: Boolean = true

    private var connectivityManager: ConnectivityManager? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var lastActiveNetworkHandle: Long? = null
    private var lastLinkSignature: String? = null

    private val seenEventIds = Collections.synchronizedSet(LinkedHashSet<String>())
    private val notifiedWaitingPanes = Collections.synchronizedSet(HashSet<String>())

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val app = application as AkhTermApp
        app.notificationHelper.ensureChannels()
        registerNetworkMonitor()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as AkhTermApp
        val creds = app.repository.credentials.value
        val hostLabel = creds?.hostName ?: "AkhTerm"

        val initialNotification = app.notificationHelper.buildConnectionNotification(
            hostName = hostLabel,
            connectionState = app.repository.connectionState.value,
            totalPanes = app.repository.status.value?.panes?.size ?: 0,
            waitingPanes = app.repository.status.value?.panes?.count { it.state == PaneState.WAITING } ?: 0,
        )
        val startedFg = runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NotificationHelper.NOTIFICATION_ID_FOREGROUND,
                    initialNotification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                )
            } else {
                startForeground(NotificationHelper.NOTIFICATION_ID_FOREGROUND, initialNotification)
            }
        }.isSuccess
        if (!startedFg) {
            stopSelf(startId)
            return START_NOT_STICKY
        }

        if (intent?.action == ACTION_STOP || creds == null || !app.preferences.backgroundMonitorEnabled.value) {
            stopSelf(startId)
            return START_NOT_STICKY
        }

        val credsKey = "${creds.deviceId}@${creds.baseUrl}"
        val credsChanged = activeCredsKey != null && activeCredsKey != credsKey
        if (intent?.action == ACTION_RECONNECT || credsChanged || activeEventSource.get() == null) {
            reconnectAttempt.set(0)
            connectNow()
        }

        return START_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        synchronized(connectionLock) {
            destroyed = true
            connectionGen += 1
            reconnectJob?.cancel()
            reconnectJob = null
            activeEventSource.getAndSet(null)?.cancel()
        }
        stopSelf(startId)
    }

    override fun onDestroy() {
        val app = application as AkhTermApp
        synchronized(connectionLock) {
            destroyed = true
            connectionGen += 1
            reconnectJob?.cancel()
            reconnectJob = null
            activeEventSource.getAndSet(null)?.cancel()
        }
        unregisterNetworkMonitor()
        val pendingAlerts = synchronized(notifiedWaitingPanes) {
            val copy = notifiedWaitingPanes.toList()
            notifiedWaitingPanes.clear()
            copy
        }
        for (paneId in pendingAlerts) {
            app.notificationHelper.cancelAlertForPane(paneId)
        }
        runCatching {
            val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            manager.cancel(NotificationHelper.NOTIFICATION_ID_FOREGROUND)
        }
        serviceScope.cancel()
        super.onDestroy()
    }

    private fun connectNow() {
        val app = application as AkhTermApp
        val creds = app.repository.credentials.value ?: run {
            stopSelf()
            return
        }

        val gen: Long
        synchronized(connectionLock) {
            if (destroyed) return
            gen = ++connectionGen
            activeCredsKey = "${creds.deviceId}@${creds.baseUrl}"
            reconnectJob?.cancel()
            reconnectJob = null
            activeEventSource.getAndSet(null)?.cancel()
        }

        val nextState = if (reconnectAttempt.get() == 0) {
            ConnectionState.CONNECTING
        } else {
            ConnectionState.RECONNECTING
        }
        app.repository.updateConnectionState(nextState)
        updateForegroundNotification(creds.hostName, nextState, app.repository.status.value)

        val listener = object : EventSourceListener() {
            private fun isCurrent(): Boolean = !destroyed && connectionGen == gen

            override fun onOpen(eventSource: EventSource, response: Response) {
                if (!isCurrent()) return
                reconnectAttempt.set(0)
                app.repository.updateConnectionState(ConnectionState.CONNECTED)
                updateForegroundNotification(creds.hostName, ConnectionState.CONNECTED, app.repository.status.value)
            }

            override fun onEvent(
                eventSource: EventSource,
                id: String?,
                type: String?,
                data: String,
            ) {
                if (!isCurrent()) return
                when (type) {
                    "snapshot" -> {
                        val snapshot = runCatching {
                            RemoteJson.decodeFromString(RemoteStatusResponse.serializer(), data)
                        }.getOrNull() ?: return
                        app.repository.updateFromSnapshot(snapshot)
                        clearResolvedWaitingAlerts(snapshot)
                        updateForegroundNotification(snapshot.hostName, ConnectionState.CONNECTED, snapshot)
                    }

                    "alert" -> {
                        val alert = runCatching {
                            RemoteJson.decodeFromString(AlertEvent.serializer(), data)
                        }.getOrNull() ?: return
                        handleAlert(alert)
                    }

                    "heartbeat" -> {
                        runCatching {
                            RemoteJson.decodeFromString(HeartbeatEvent.serializer(), data)
                        }
                    }
                }
            }

            override fun onClosed(eventSource: EventSource) {
                if (!isCurrent()) return
                activeEventSource.compareAndSet(eventSource, null)
                scheduleReconnect("Stream closed", gen)
            }

            override fun onFailure(
                eventSource: EventSource,
                t: Throwable?,
                response: Response?,
            ) {
                if (!isCurrent()) return
                activeEventSource.compareAndSet(eventSource, null)

                if (response?.code == 401) {
                    app.repository.updateConnectionState(
                        ConnectionState.UNAUTHORIZED,
                        "HTTP 401 Unauthorized",
                    )
                    updateForegroundNotification(creds.hostName, ConnectionState.UNAUTHORIZED, null)
                    return
                }
                scheduleReconnect(t?.message ?: response?.let { "HTTP ${it.code}" } ?: "Disconnected", gen)
            }
        }

        val eventSource = app.repository.openGlobalEventStream(listener)
        if (eventSource == null) {
            stopSelf()
            return
        }
        var stale = false
        synchronized(connectionLock) {
            if (destroyed || connectionGen != gen) {
                stale = true
            } else {
                activeEventSource.getAndSet(eventSource)?.cancel()
            }
        }
        if (stale) {
            eventSource.cancel()
        }
    }

    private fun handleAlert(alert: AlertEvent) {
        val app = application as AkhTermApp
        val isNew = synchronized(seenEventIds) {
            if (seenEventIds.contains(alert.eventId)) {
                false
            } else {
                if (seenEventIds.size >= MAX_SEEN_EVENTS) {
                    val first = seenEventIds.iterator().next()
                    seenEventIds.remove(first)
                }
                seenEventIds.add(alert.eventId)
                true
            }
        }
        if (!isNew) return

        if (alert.shouldNotify) {
            if (alert.state == PaneState.WAITING) {
                notifiedWaitingPanes.add(alert.paneId)
            }
            app.notificationHelper.postAlertNotification(alert)
        }
    }

    private fun clearResolvedWaitingAlerts(snapshot: RemoteStatusResponse) {
        val app = application as AkhTermApp
        val currentlyWaiting = snapshot.panes
            .filter { it.state == PaneState.WAITING }
            .map { it.paneId }
            .toSet()

        val resolved = synchronized(notifiedWaitingPanes) {
            val toRemove = notifiedWaitingPanes.filter { it !in currentlyWaiting }
            notifiedWaitingPanes.removeAll(toRemove.toSet())
            toRemove
        }
        for (paneId in resolved) {
            app.notificationHelper.cancelAlertForPane(paneId)
        }
    }

    private fun scheduleReconnect(reason: String, expectedGen: Long) {
        val app = application as AkhTermApp
        val creds = app.repository.credentials.value ?: run {
            stopSelf()
            return
        }
        synchronized(connectionLock) {
            if (destroyed || connectionGen != expectedGen) return
            app.repository.updateConnectionState(ConnectionState.RECONNECTING, reason)
            updateForegroundNotification(creds.hostName, ConnectionState.RECONNECTING, app.repository.status.value)
            if (!hasNetwork) {
                reconnectJob?.cancel()
                reconnectJob = null
                return
            }
            val attempt = reconnectAttempt.getAndIncrement()
            val delayMs = computeBackoffMs(attempt)
            reconnectJob?.cancel()
            reconnectJob = serviceScope.launch {
                delay(delayMs)
                if (!destroyed && connectionGen == expectedGen && hasNetwork) {
                    connectNow()
                }
            }
        }
    }

    private fun updateForegroundNotification(
        hostName: String,
        connectionState: ConnectionState,
        snapshot: RemoteStatusResponse?,
    ) {
        if (destroyed) return
        val app = application as AkhTermApp
        val total = snapshot?.panes?.size ?: 0
        val waiting = snapshot?.panes?.count { it.state == PaneState.WAITING } ?: 0
        val notification = app.notificationHelper.buildConnectionNotification(
            hostName = hostName,
            connectionState = connectionState,
            totalPanes = total,
            waitingPanes = waiting,
        )
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        manager.notify(NotificationHelper.NOTIFICATION_ID_FOREGROUND, notification)
    }

    private fun registerNetworkMonitor() {
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
        connectivityManager = cm
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                val handle = network.networkHandle
                val previous = lastActiveNetworkHandle
                lastActiveNetworkHandle = handle
                hasNetwork = true
                val app = application as AkhTermApp
                val state = app.repository.connectionState.value
                if (state == ConnectionState.UNAUTHORIZED || destroyed) return
                // Reconnect immediately on network switch (Wi-Fi <-> Cellular/VPN) or recovery
                if (previous != null && previous != handle || activeEventSource.get() == null) {
                    reconnectAttempt.set(0)
                    serviceScope.launch {
                        connectNow()
                    }
                }
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                if (destroyed) return
                val sig = "${network.networkHandle}:${linkProperties.interfaceName}:${linkProperties.linkAddresses.joinToString(",")}"
                val prev = lastLinkSignature
                lastLinkSignature = sig
                hasNetwork = true
                val app = application as AkhTermApp
                if (prev != null && prev != sig && app.repository.connectionState.value != ConnectionState.UNAUTHORIZED) {
                    reconnectAttempt.set(0)
                    serviceScope.launch {
                        connectNow()
                    }
                }
            }

            override fun onLost(network: Network) {
                if (lastActiveNetworkHandle == network.networkHandle) {
                    lastActiveNetworkHandle = null
                    lastLinkSignature = null
                    val stillOnline = cm.activeNetwork != null
                    hasNetwork = stillOnline
                    synchronized(connectionLock) {
                        if (!stillOnline) {
                            reconnectJob?.cancel()
                            reconnectJob = null
                        }
                        activeEventSource.getAndSet(null)?.cancel()
                    }
                    val app = application as AkhTermApp
                    val creds = app.repository.credentials.value ?: return
                    if (!destroyed && app.repository.connectionState.value != ConnectionState.UNAUTHORIZED) {
                        app.repository.updateConnectionState(ConnectionState.RECONNECTING)
                        updateForegroundNotification(
                            creds.hostName,
                            ConnectionState.RECONNECTING,
                            app.repository.status.value,
                        )
                    }
                }
            }
        }
        networkCallback = callback
        runCatching { cm.registerDefaultNetworkCallback(callback) }
    }

    private fun unregisterNetworkMonitor() {
        val cm = connectivityManager ?: return
        val cb = networkCallback ?: return
        runCatching { cm.unregisterNetworkCallback(cb) }
        networkCallback = null
    }

    companion object {
        private const val ACTION_START = "org.akhterm.mobile.service.START"
        private const val ACTION_RECONNECT = "org.akhterm.mobile.service.RECONNECT"
        private const val ACTION_STOP = "org.akhterm.mobile.service.STOP"
        private const val MAX_SEEN_EVENTS = 200

        fun computeBackoffMs(attempt: Int): Long {
            val shift = attempt.coerceIn(0, 5)
            val base = 1_000L shl shift
            return base.coerceAtMost(30_000L)
        }

        fun start(context: Context, reconnect: Boolean = false) {
            val intent = Intent(context, RemoteMonitorService::class.java).apply {
                action = if (reconnect) ACTION_RECONNECT else ACTION_START
            }
            runCatching { ContextCompat.startForegroundService(context, intent) }
        }

        fun stop(context: Context) {
            val intent = Intent(context, RemoteMonitorService::class.java).apply {
                action = ACTION_STOP
            }
            context.stopService(intent)
        }
    }
}
