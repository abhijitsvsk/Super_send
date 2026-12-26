package dev.localinbox.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Foreground keep-alive service active ONLY while local peer transfers are running.
 * Uses `connectedDevice` (avoiding Android 15+'s 6h/24h `dataSync` cap) and holds
 * a WifiLock + partial WakeLock only during active transfers.
 *
 * State tracking prevents `ForegroundServiceDidNotStartInTimeException` when fast
 * LAN transfers call `startOrUpdate` and `stop` back-to-back within milliseconds.
 */
class TransferForegroundService : Service() {
  companion object {
    private const val CHANNEL_ID = "localinbox_transfers"
    private const val NOTIFICATION_ID = 4201
    private const val ACTION_START_OR_UPDATE = "dev.localinbox.action.TRANSFER_START"
    private const val EXTRA_COUNT = "active_count"
    private const val EXTRA_LABEL = "label"
    private const val EXTRA_KEEP_ALIVE = "keep_alive"
    private const val WAKE_LOCK_TIMEOUT_MS = 30L * 60L * 1000L

    private val stateLock = Any()
    private var shouldRun = false
    private var keepAlive = false
    private var pendingStart = false
    private var isForeground = false
    private var latestCount = 0
    private var latestLabel: String? = null

    fun setBackgroundListen(context: Context, enabled: Boolean) {
      val dispatch: Boolean
      val activeNow: Int
      val labelNow: String?
      synchronized(stateLock) {
        keepAlive = enabled
        shouldRun = enabled || latestCount > 0
        activeNow = latestCount
        labelNow = latestLabel
        dispatch = shouldRun && !pendingStart
        if (dispatch && !isForeground) {
          pendingStart = true
        }
      }
      if (dispatch) {
        dispatchStart(context, activeNow, labelNow, enabled)
      } else if (!enabled) {
        stopIfIdle(context)
      }
    }

    fun startOrUpdate(context: Context, activeCount: Int, label: String?) {
      if (activeCount <= 0) {
        val stayAlive: Boolean
        synchronized(stateLock) {
          latestCount = 0
          latestLabel = null
          shouldRun = keepAlive
          stayAlive = keepAlive
        }
        if (stayAlive) {
          dispatchStart(context, 0, null, true)
        } else {
          stopIfIdle(context)
        }
        return
      }
      val shouldDispatchStart: Boolean
      val keepAliveNow: Boolean
      synchronized(stateLock) {
        shouldRun = true
        latestCount = activeCount
        latestLabel = label
        keepAliveNow = keepAlive
        shouldDispatchStart = !pendingStart
        if (!isForeground) {
          pendingStart = true
        }
      }
      if (!shouldDispatchStart) {
        return
      }
      dispatchStart(context, activeCount, label, keepAliveNow)
    }

    private fun dispatchStart(context: Context, activeCount: Int, label: String?, keepAliveNow: Boolean) {
      val intent = Intent(context, TransferForegroundService::class.java).apply {
        action = ACTION_START_OR_UPDATE
        putExtra(EXTRA_COUNT, activeCount)
        putExtra(EXTRA_LABEL, label)
        putExtra(EXTRA_KEEP_ALIVE, keepAliveNow)
      }
      try {
        ContextCompat.startForegroundService(context, intent)
      } catch (_: Throwable) {
        synchronized(stateLock) {
          pendingStart = false
          if (!isForeground) {
            shouldRun = false
            latestCount = 0
            latestLabel = null
          }
        }
      }
    }

    fun stop(context: Context) {
      val stayAlive: Boolean
      synchronized(stateLock) {
        latestCount = 0
        latestLabel = null
        shouldRun = keepAlive
        stayAlive = keepAlive
      }
      if (stayAlive) {
        dispatchStart(context, 0, null, true)
      } else {
        stopIfIdle(context)
      }
    }

    private fun stopIfIdle(context: Context) {
      val callStopService: Boolean
      synchronized(stateLock) {
        // Never call stopService() while a startForegroundService() transition is in flight;
        // onStartCommand() will satisfy startForeground() first and immediately stopSelf().
        callStopService = !shouldRun && !pendingStart && isForeground
      }
      if (callStopService) {
        try {
          context.stopService(Intent(context, TransferForegroundService::class.java))
        } catch (_: Throwable) {
          // Ignore if service was not running.
        }
      }
    }

    private fun buildStaticNotification(
      context: Context,
      activeCount: Int,
      label: String?,
      keepAliveNow: Boolean
    ): Notification {
      val openIntent = Intent(context, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
      }
      val pendingFlags = PendingIntent.FLAG_UPDATE_CURRENT or
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) PendingIntent.FLAG_IMMUTABLE else 0
      val pi = PendingIntent.getActivity(context, 0, openIntent, pendingFlags)

      val subtitle = when {
        activeCount > 1 && !label.isNullOrBlank() -> "$activeCount active transfers ($label)"
        activeCount > 0 && !label.isNullOrBlank() -> "Transferring ($label)"
        activeCount > 1 -> "$activeCount active transfers"
        activeCount == 1 -> "Local transfer in progress"
        keepAliveNow -> "Listening on local Wi-Fi"
        else -> "Local transfer in progress"
      }

      val icon = if (activeCount > 0) {
        android.R.drawable.stat_sys_download
      } else {
        android.R.drawable.stat_notify_sync_noanim
      }

      return NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(icon)
        .setContentTitle("Super Send")
        .setContentText(subtitle)
        .setOngoing(true)
        .setSilent(true)
        .setPriority(NotificationCompat.PRIORITY_LOW)
        .setCategory(if (activeCount > 0) NotificationCompat.CATEGORY_PROGRESS else NotificationCompat.CATEGORY_SERVICE)
        .setContentIntent(pi)
        .build()
    }
  }

  private var wakeLock: PowerManager.WakeLock? = null
  private var wifiLock: WifiManager.WifiLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    ensureChannel()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val count: Int
    val label: String?
    val keepAliveNow: Boolean
    synchronized(stateLock) {
      count = if (shouldRun) latestCount else (intent?.getIntExtra(EXTRA_COUNT, 0) ?: 0)
      label = if (count > 0) (latestLabel ?: intent?.getStringExtra(EXTRA_LABEL)) else null
      keepAliveNow = keepAlive || (intent?.getBooleanExtra(EXTRA_KEEP_ALIVE, false) ?: false)
    }

    // Always satisfy startForeground() first to uphold Android 8-15+ FGS start contract.
    val notification = buildStaticNotification(this, count, label, keepAliveNow)
    val fgsType = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
    } else {
      0
    }
    try {
      ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, fgsType)
    } catch (_: Throwable) {
      synchronized(stateLock) {
        pendingStart = false
        isForeground = false
        shouldRun = false
        latestCount = 0
        latestLabel = null
      }
      releaseLocks()
      stopSelf(startId)
      return START_NOT_STICKY
    }

    val keepRunning: Boolean
    val holdWakeLock: Boolean
    synchronized(stateLock) {
      pendingStart = false
      isForeground = true
      keepRunning = shouldRun && (latestCount > 0 || keepAlive)
      holdWakeLock = latestCount > 0
      if (!keepRunning) {
        isForeground = false
      }
    }

    if (!keepRunning) {
      releaseLocks()
      stopSelf(startId)
      return START_NOT_STICKY
    }

    acquireLocks(holdWakeLock)
    return START_NOT_STICKY
  }

  override fun onTimeout(startId: Int) {
    resetState()
    releaseLocks()
    stopSelf(startId)
  }

  override fun onTimeout(startId: Int, fgsType: Int) {
    resetState()
    releaseLocks()
    stopSelf(startId)
  }

  override fun onDestroy() {
    resetState()
    releaseLocks()
    super.onDestroy()
  }

  private fun resetState() {
    synchronized(stateLock) {
      pendingStart = false
      isForeground = false
      shouldRun = false
      latestCount = 0
      latestLabel = null
    }
  }

  private fun acquireLocks(holdWakeLock: Boolean) {
    if (holdWakeLock) {
      try {
        if (wakeLock == null) {
          val pm = applicationContext.getSystemService(Context.POWER_SERVICE) as? PowerManager
          wakeLock = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "localinbox:transfer")?.apply {
            setReferenceCounted(false)
          }
        }
        wakeLock?.let {
          if (!it.isHeld) {
            it.acquire(WAKE_LOCK_TIMEOUT_MS)
          }
        }
      } catch (_: Throwable) {
        // Best-effort lock acquisition.
      }
    } else {
      try {
        wakeLock?.let {
          if (it.isHeld) it.release()
        }
      } catch (_: Throwable) {
        // Ignore release errors.
      } finally {
        wakeLock = null
      }
    }

    if (holdWakeLock) {
      try {
        if (wifiLock == null) {
          val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
          val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            WifiManager.WIFI_MODE_FULL_LOW_LATENCY
          } else {
            @Suppress("DEPRECATION")
            WifiManager.WIFI_MODE_FULL_HIGH_PERF
          }
          wifiLock = wifi?.createWifiLock(mode, "localinbox:wifi-transfer")?.apply {
            setReferenceCounted(false)
          }
        }
        wifiLock?.let {
          if (!it.isHeld) {
            it.acquire()
          }
        }
      } catch (_: Throwable) {
        // Best-effort lock acquisition.
      }
    } else {
      try {
        wifiLock?.let {
          if (it.isHeld) it.release()
        }
      } catch (_: Throwable) {
        // Ignore release errors.
      } finally {
        wifiLock = null
      }
    }
  }

  private fun releaseLocks() {
    try {
      wakeLock?.let {
        if (it.isHeld) it.release()
      }
    } catch (_: Throwable) {
      // Ignore release errors.
    } finally {
      wakeLock = null
    }

    try {
      wifiLock?.let {
        if (it.isHeld) it.release()
      }
    } catch (_: Throwable) {
      // Ignore release errors.
    } finally {
      wifiLock = null
    }
  }

  private fun ensureChannel() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val nm = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
      val channel = NotificationChannel(
        CHANNEL_ID,
        "Local Transfers",
        NotificationManager.IMPORTANCE_LOW
      ).apply {
        description = "Keeps local peer-to-peer file transfers active"
        setShowBadge(false)
      }
      nm.createNotificationChannel(channel)
    }
  }
}
