package dev.localinbox.app

import android.Manifest
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.util.Log

/**
 * Battery-safe periodic sync nudge triggered ONLY while the phone is:
 *  - charging
 *  - on an unmetered Wi-Fi network
 *  - not in low-battery state
 * Zero battery drain on older phones when unplugged.
 */
class ChargingSyncJobService : JobService() {
  companion object {
    private const val JOB_ID = 4209
    private const val INTERVAL_MS = 15L * 60L * 1000L
    private const val TAG = "SuperSendChargingSync"

    fun schedule(context: Context, enabled: Boolean) {
      val scheduler = context.getSystemService(Context.JOB_SCHEDULER_SERVICE) as? JobScheduler ?: return
      if (!enabled) {
        scheduler.cancel(JOB_ID)
        return
      }
      val component = ComponentName(context, ChargingSyncJobService::class.java)
      val canPersist = context.checkSelfPermission(Manifest.permission.RECEIVE_BOOT_COMPLETED) ==
        PackageManager.PERMISSION_GRANTED
      val info = JobInfo.Builder(JOB_ID, component)
        .setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
        .setRequiresCharging(true)
        .setRequiresBatteryNotLow(true)
        .setPeriodic(INTERVAL_MS)
        .setPersisted(canPersist)
        .build()
      try {
        scheduler.schedule(info)
      } catch (t: Throwable) {
        Log.w(TAG, "Failed to schedule charging sync job: ${t.message}")
      }
    }
  }

  override fun onStartJob(params: JobParameters?): Boolean {
    // Only nudge if the WebView/Rust engine is already alive in this process so we don't spin up
    // heavy WebView state unnecessarily.
    LocalInboxPlugin.nudgeSyncIfAlive()
    return false
  }

  override fun onStopJob(params: JobParameters?): Boolean = false
}
