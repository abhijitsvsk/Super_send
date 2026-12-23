package dev.localinbox.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

class MainActivity : TauriActivity() {
  private var multicastLock: WifiManager.MulticastLock? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    // Stage cold-start Share-Sheet intent before WebView/plugin loads so it is never lost.
    if (intent?.action == Intent.ACTION_SEND || intent?.action == Intent.ACTION_SEND_MULTIPLE) {
      LocalInboxPlugin.stageIntent(this, intent)
      intent = Intent(Intent.ACTION_MAIN)
    }

    // Request notification permission on Android 13+ so active transfer notifications show.
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS)
        != PackageManager.PERMISSION_GRANTED
      ) {
        ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1001)
      }
    }
  }

  override fun onResume() {
    super.onResume()
    try {
      val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
      if (wifi != null && multicastLock == null) {
        multicastLock = wifi.createMulticastLock("localinbox-mdns").apply {
          setReferenceCounted(false)
          acquire()
        }
      }
    } catch (_: Throwable) {
      // Best-effort: hotspot mode / restricted OEM ROMs fall back to gateway / QR / manual IP.
    }
  }

  override fun onPause() {
    super.onPause()
    try {
      multicastLock?.let {
        if (it.isHeld) it.release()
      }
    } catch (_: Throwable) {
      // Ignore release errors during teardown.
    } finally {
      multicastLock = null
    }
  }
}
