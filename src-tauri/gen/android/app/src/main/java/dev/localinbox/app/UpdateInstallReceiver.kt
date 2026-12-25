package dev.localinbox.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner

/**
 * Receives `PackageInstaller.Session` commit callbacks for in-app Super Send APK updates.
 * Handles Android 14-17 `STATUS_PENDING_USER_ACTION` safely whether foregrounded or backgrounded.
 */
class UpdateInstallReceiver : BroadcastReceiver() {
  companion object {
    const val ACTION_INSTALL_RESULT = "dev.localinbox.action.UPDATE_INSTALL_RESULT"
    private const val CHANNEL_ID = "supersend_updates"
    private const val NOTIFICATION_ID = 4202
  }

  override fun onReceive(context: Context, intent: Intent) {
    val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
    val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)

    when (status) {
      PackageInstaller.STATUS_PENDING_USER_ACTION -> {
        val confirmIntent: Intent? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
          intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
        } else {
          @Suppress("DEPRECATION")
          intent.getParcelableExtra(Intent.EXTRA_INTENT) as? Intent
        }
        if (confirmIntent == null) {
          LocalInboxPlugin.reportInstallStatus("error", "Installer did not return a confirmation screen.")
          return
        }
        confirmIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

        val isForeground = try {
          ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)
        } catch (_: Throwable) {
          false
        }

        if (isForeground) {
          try {
            context.startActivity(confirmIntent)
            LocalInboxPlugin.reportInstallStatus("prompted", "Confirm update in Android dialog.")
            return
          } catch (_: Throwable) {
            // Fall through to notification fallback if BAL restriction triggers.
          }
        }
        postConfirmNotification(context, confirmIntent)
        LocalInboxPlugin.reportInstallStatus("prompted", "Tap the update notification to finish installing.")
      }

      PackageInstaller.STATUS_SUCCESS -> {
        LocalInboxPlugin.reportInstallStatus("success", "Update installed.")
      }

      PackageInstaller.STATUS_FAILURE_ABORTED -> {
        LocalInboxPlugin.reportInstallStatus("aborted", "Update cancelled.")
      }

      PackageInstaller.STATUS_FAILURE_CONFLICT -> {
        LocalInboxPlugin.reportInstallStatus("error", "Signature or version conflict with installed app.")
      }

      PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> {
        LocalInboxPlugin.reportInstallStatus("error", "APK is incompatible with this phone.")
      }

      PackageInstaller.STATUS_FAILURE_INVALID -> {
        LocalInboxPlugin.reportInstallStatus("error", "Update APK is invalid or corrupted.")
      }

      PackageInstaller.STATUS_FAILURE_STORAGE -> {
        LocalInboxPlugin.reportInstallStatus("error", "Not enough storage space to install update.")
      }

      else -> {
        LocalInboxPlugin.reportInstallStatus("error", message ?: "Update failed (status $status).")
      }
    }
  }

  private fun postConfirmNotification(context: Context, confirmIntent: Intent) {
    try {
      val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        val channel = NotificationChannel(
          CHANNEL_ID,
          "App Updates",
          NotificationManager.IMPORTANCE_HIGH
        ).apply {
          description = "Prompts to install downloaded Super Send updates"
        }
        nm.createNotificationChannel(channel)
      }
      val flags = PendingIntent.FLAG_UPDATE_CURRENT or
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) PendingIntent.FLAG_IMMUTABLE else 0
      val pi = PendingIntent.getActivity(context, 0, confirmIntent, flags)
      val notif = NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(android.R.drawable.stat_sys_download_done)
        .setContentTitle("Super Send update ready")
        .setContentText("Tap to confirm installing the new version.")
        .setAutoCancel(true)
        .setPriority(NotificationCompat.PRIORITY_HIGH)
        .setContentIntent(pi)
        .build()
      nm.notify(NOTIFICATION_ID, notif)
    } catch (_: Throwable) {
      // Ignore notification errors.
    }
  }
}
