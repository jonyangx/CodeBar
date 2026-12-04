package io.codebar.android

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.LiveData
import androidx.lifecycle.MutableLiveData
import java.util.concurrent.Executors

internal class CodeBarSession(
    val hookPort: Int,
    val uiPort: Int,
)

internal sealed interface ReceiverState {
    data object Stopped : ReceiverState
    data object Starting : ReceiverState
    data class Running(val session: CodeBarSession) : ReceiverState
    data object Stopping : ReceiverState
    data class Failed(val message: String, val session: CodeBarSession? = null) : ReceiverState
}

class CodeBarService : Service() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var ownsNative = false
    private var destroyed = false
    private var stopAfterStart = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> startReceiver(intent.getIntExtra(EXTRA_PORT, DEFAULT_PORT))
            ACTION_STOP -> when (val current = state.value) {
                ReceiverState.Starting -> stopAfterStart = true
                is ReceiverState.Running -> stopReceiver(current.session)
                is ReceiverState.Failed -> if (current.session != null) {
                    stopReceiver(current.session)
                } else {
                    stopSelf(startId)
                }
                ReceiverState.Stopping -> Unit
                else -> stopSelf(startId)
            }
            else -> stopSelf(startId)
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        destroyed = true
        if (ownsNative) {
            worker.execute { runCatching { NativeCodeBar.nativeStop() } }
            mutableState.value = ReceiverState.Stopped
        }
        super.onDestroy()
    }

    private fun startReceiver(port: Int) {
        val current = state.value
        if (current != ReceiverState.Stopped && (current !is ReceiverState.Failed || current.session != null)) {
            return
        }
        if (port !in 1..65535) {
            finish(ReceiverState.Failed(getString(R.string.invalid_port)))
            return
        }
        try {
            createNotificationChannel()
            val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            } else {
                0
            }
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification(getString(R.string.state_starting)), type)
        } catch (error: RuntimeException) {
            finish(ReceiverState.Failed(getString(R.string.start_failed)))
            return
        }

        ownsNative = true
        mutableState.value = ReceiverState.Starting
        worker.execute {
            val result = runCatching {
                // 鉴权已移除：两个监听器完全开放，与桌面 CodeBar 行为一致。
                val response = NativeCodeBar.nativeStart(port, "", "")
                val uiPort = parsePort(response) ?: error(response.ifBlank { getString(R.string.start_failed) })
                CodeBarSession(port, uiPort)
            }
            mainHandler.post {
                if (destroyed) return@post
                result.fold(
                    onSuccess = { session ->
                        if (stopAfterStart) {
                            stopReceiver(session)
                        } else {
                            mutableState.value = ReceiverState.Running(session)
                            updateNotification(getString(R.string.state_running, port))
                        }
                    },
                    onFailure = { finish(ReceiverState.Failed(errorMessage(it, R.string.start_failed))) },
                )
            }
        }
    }

    private fun stopReceiver(session: CodeBarSession) {
        mutableState.value = ReceiverState.Stopping
        updateNotification(getString(R.string.state_stopping))
        worker.execute {
            val result = runCatching {
                val response = NativeCodeBar.nativeStop()
                check(response.isEmpty()) { response }
            }
            mainHandler.post {
                if (destroyed) return@post
                result.fold(
                    onSuccess = { finish(ReceiverState.Stopped) },
                    onFailure = {
                        val message = errorMessage(it, R.string.stop_failed)
                        mutableState.value = ReceiverState.Failed(message, session)
                        updateNotification(getString(R.string.stop_failed))
                    },
                )
            }
        }
    }

    private fun finish(state: ReceiverState) {
        ownsNative = false
        stopAfterStart = false
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
        mutableState.value = state
    }

    private fun errorMessage(error: Throwable, fallback: Int): String = when (error) {
        is LinkageError -> getString(R.string.native_unavailable)
        is IllegalStateException -> error.message ?: getString(fallback)
        else -> getString(fallback)
    }

    private fun createNotificationChannel() {
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL_ID, getString(R.string.notification_channel), NotificationManager.IMPORTANCE_LOW)
                .apply { description = getString(R.string.notification_description) },
        )
    }

    private fun notification(text: String): Notification {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), flags)
        val stop = PendingIntent.getService(this, 0, Intent(this, CodeBarService::class.java).setAction(ACTION_STOP), flags)
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_codebar)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(text)
            .setContentIntent(open)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .addAction(0, getString(R.string.notification_stop), stop)
            .build()
    }

    private fun updateNotification(text: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(text))
    }

    companion object {
        private const val ACTION_START = "io.codebar.android.START"
        private const val ACTION_STOP = "io.codebar.android.STOP"
        private const val EXTRA_PORT = "port"
        private const val CHANNEL_ID = "codebar-receiver"
        private const val NOTIFICATION_ID = 1
        // A process-wide worker orders JNI calls even if Android recreates the service.
        private val worker = Executors.newSingleThreadExecutor()
        private val mutableState = MutableLiveData<ReceiverState>(ReceiverState.Stopped)
        internal val state: LiveData<ReceiverState> = mutableState

        internal fun start(context: Context, port: Int) {
            val intent = Intent(context, CodeBarService::class.java).setAction(ACTION_START).putExtra(EXTRA_PORT, port)
            ContextCompat.startForegroundService(context, intent)
        }

        internal fun stop(context: Context) {
            context.startService(Intent(context, CodeBarService::class.java).setAction(ACTION_STOP))
        }
    }
}
