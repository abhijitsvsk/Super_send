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
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import android.view.View

class MainActivity : TauriActivity() {
  companion object {
    @Volatile
    var isForeground: Boolean = false
      private set
  }

  private var multicastLock: WifiManager.MulticastLock? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    // Keep WebView safely clear of Android status bar, cutouts, gesture bar, and IME keyboard.
    findViewById<View>(android.R.id.content)?.let { root ->
      ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
        val bars = insets.getInsets(
          WindowInsetsCompat.Type.systemBars() or
            WindowInsetsCompat.Type.displayCutout() or
            WindowInsetsCompat.Type.ime()
        )
        v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
        insets
      }
      ViewCompat.requestApplyInsets(root)
    }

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
    isForeground = true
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
    isForeground = false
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
