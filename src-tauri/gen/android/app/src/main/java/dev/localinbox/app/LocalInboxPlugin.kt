package dev.localinbox.app

import android.Manifest
import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.provider.Settings
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.content.pm.PackageInfoCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.lang.ref.WeakReference
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class IdentityKeyArgs {
  var legacySeedHex: String? = null
}

@InvokeArg
class TransferStateArgs {
  var active: Boolean = false
  var activeCount: Int = 0
  var label: String? = null
  var bytesDone: Long = 0L
  var totalBytes: Long = 0L
  var speedBps: Long = 0L
  var attachmentId: String? = null
}

@InvokeArg
class StageUriArgs {
  var uri: String? = null
}

@InvokeArg
class InstallApkArgs {
  var path: String? = null
  var expectedVersionCode: Long = 0L
  var expectedCertSha256: String? = null
}

@InvokeArg
class OpenSavedUriArgs {
  var uriOrPath: String? = null
  var mimeType: String? = null
}

@InvokeArg
class PickSaveDirArgs {
  var previousTreeUri: String? = null
}

@InvokeArg
class ReleaseSaveDirArgs {
  var treeUri: String? = null
}

@InvokeArg
class ExportToTreeUriArgs {
  var tempPath: String? = null
  var fileName: String? = null
  var mimeType: String? = null
  var treeUri: String? = null
}

@InvokeArg
class ExportJsonArgs {
  var fileName: String? = null
  var content: String? = null
}

@InvokeArg
class BackgroundListenArgs {
  var enabled: Boolean = false
}

@InvokeArg
class NotifyMessageArgs {
  var title: String? = null
  var body: String? = null
  var peerId: String? = null
}

@InvokeArg
class ChargingSyncArgs {
  var enabled: Boolean = false
}

@TauriPlugin
class LocalInboxPlugin(private val activity: Activity) : Plugin(activity) {
  @Volatile
  private var pendingPrevTreeUri: String? = null

  @Volatile
  private var pendingJsonContent: String? = null
  companion object {
    private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
    private const val KEY_ALIAS = "dev.localinbox.identity.wrap.v1"
    private const val PREFS_NAME = "localinbox_secure_identity"
    private const val PREF_CIPHERTEXT = "wrapped_seed_ct"
    private const val PREF_IV = "wrapped_seed_iv"
    private const val GCM_TAG_BITS = 128
    private const val COPY_BUFFER_BYTES = 64 * 1024

    private val keyLock = Any()
    private val shareLock = Any()
    private val pendingShares = ArrayDeque<JSObject>()
    // Dedicated executors so large SAF exports / APK installs never block quick cache/status calls.
    private val ioExecutor = Executors.newSingleThreadExecutor()
    private val quickExecutor = Executors.newSingleThreadExecutor()

    fun dispatchCancelTransfer(attachmentId: String) {
      val wv = activeWebView?.get() ?: return
      val safeJson = JSONObject.quote(attachmentId)
      wv.post {
        try {
          wv.evaluateJavascript(
            "window.dispatchEvent(new CustomEvent('supersend-cancel-transfer', { detail: { attachmentId: $safeJson } }));",
            null
          )
        } catch (_: Throwable) {
          // Ignore if WebView is shutting down.
        }
      }
    }

    @Volatile
    private var activeWebView: WeakReference<WebView>? = null

    @Volatile
    private var pendingOpenPeerId: String? = null

    fun setPendingOpenPeer(peerId: String?) {
      if (peerId.isNullOrBlank()) return
      pendingOpenPeerId = peerId
      val wv = activeWebView?.get() ?: return
      val safeJson = JSONObject.quote(peerId)
      wv.post {
        try {
          wv.evaluateJavascript(
            "window.dispatchEvent(new CustomEvent('supersend-open-peer', { detail: { peerId: $safeJson } }));",
            null
          )
        } catch (_: Throwable) {
          // Ignore if WebView is shutting down.
        }
      }
    }

    fun nudgeSyncIfAlive() {
      val wv = activeWebView?.get() ?: return
      wv.post {
        try {
          wv.evaluateJavascript("window.dispatchEvent(new CustomEvent('supersend-charging-sync'));", null)
        } catch (_: Throwable) {
          // Ignore if WebView is shutting down.
        }
      }
    }

    fun reportInstallStatus(status: String, message: String) {
      val wv = activeWebView?.get() ?: return
      val safeStatusJson = JSONObject.quote(status)
      val safeMsgJson = JSONObject.quote(message)
      wv.post {
        try {
          wv.evaluateJavascript(
            "window.dispatchEvent(new CustomEvent('supersend-update-status', { detail: { status: $safeStatusJson, message: $safeMsgJson } }));",
            null
          )
        } catch (_: Throwable) {
          // Ignore if WebView is shutting down.
        }
      }
    }

    fun stageIntent(context: Context, intent: Intent?) {
      if (intent == null) return
      val action = intent.action ?: return
      if (action != Intent.ACTION_SEND && action != Intent.ACTION_SEND_MULTIPLE) return

      val appCtx = context.applicationContext
      val sharedText = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
      val uris = extractStreamUris(intent, action)

      if (!sharedText.isNullOrBlank()) {
        val item = JSObject().apply {
          put("kind", "text")
          put("text", sharedText)
        }
        synchronized(shareLock) {
          pendingShares.addLast(item)
        }
        notifyWebView()
      }

      if (uris.isNotEmpty()) {
        val mimeFallback = intent.type ?: "application/octet-stream"
        ioExecutor.execute {
          for (uri in uris) {
            val staged = copyUriToStaging(appCtx, uri, mimeFallback) ?: continue
            synchronized(shareLock) {
              pendingShares.addLast(staged)
            }
            notifyWebView()
          }
        }
      }
    }

    private fun extractStreamUris(intent: Intent, action: String): List<Uri> {
      return when (action) {
        Intent.ACTION_SEND -> {
          val single: Uri? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
          } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra(Intent.EXTRA_STREAM) as? Uri
          }
          if (single != null) listOf(single) else emptyList()
        }
        Intent.ACTION_SEND_MULTIPLE -> {
          val list: ArrayList<Uri>? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
          } else {
            @Suppress("DEPRECATION")
            intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
          }
          list ?: emptyList()
        }
        else -> emptyList()
      }
    }

    private fun copyUriToStaging(context: Context, uri: Uri, mimeFallback: String): JSObject? {
      return try {
        val resolver = context.contentResolver
        val rawName = queryDisplayName(context, uri) ?: "shared_file"
        val safeName = sanitizeDisplayName(rawName)
        val mime = resolver.getType(uri) ?: mimeFallback
        val stagingDir = File(context.filesDir, "shared_incoming").apply { mkdirs() }
        val uniquePrefix = UUID.randomUUID().toString().replace("-", "").take(12)
        val destFile = File(stagingDir, "${uniquePrefix}_$safeName")

        resolver.openInputStream(uri)?.use { input ->
          FileOutputStream(destFile).use { output ->
            val buf = ByteArray(COPY_BUFFER_BYTES)
            while (true) {
              val read = input.read(buf)
              if (read <= 0) break
              output.write(buf, 0, read)
            }
            output.flush()
          }
        } ?: return null

        JSObject().apply {
          put("kind", "file")
          put("path", destFile.absolutePath)
          put("fileName", safeName)
          put("mimeType", mime)
        }
      } catch (_: Throwable) {
        null
      }
    }

    private fun queryDisplayName(context: Context, uri: Uri): String? {
      return try {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
          if (cursor.moveToFirst()) {
            val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (idx >= 0) cursor.getString(idx) else null
          } else {
            null
          }
        }
      } catch (_: Throwable) {
        null
      }
    }

    private fun sanitizeDisplayName(raw: String): String {
      val base = raw.substringAfterLast('/').substringAfterLast('\\')
      val cleaned = buildString(base.length) {
        for (ch in base) {
          when {
            ch.code < 0x20 || ch.code == 0x7f -> continue
            ch == '/' || ch == '\\' || ch == ':' || ch == '*' || ch == '?' || ch == '"' || ch == '<' || ch == '>' || ch == '|' -> append('_')
            else -> append(ch)
          }
        }
      }.trim().trim('.').take(120)
      return if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") "shared_file" else cleaned
    }

    private fun notifyWebView() {
      val wv = activeWebView?.get() ?: return
      wv.post {
        try {
          wv.evaluateJavascript("window.dispatchEvent(new CustomEvent('localinbox-share'));", null)
        } catch (_: Throwable) {
          // Ignore if WebView is shutting down.
        }
      }
    }
  }

  override fun load(webView: WebView) {
    activeWebView = WeakReference(webView)
    stageIntent(activity, activity.intent)
    activity.intent?.getStringExtra("open_peer_id")?.let { pid ->
      setPendingOpenPeer(pid)
      activity.intent?.removeExtra("open_peer_id")
    }
    if (activity.intent?.action == Intent.ACTION_SEND || activity.intent?.action == Intent.ACTION_SEND_MULTIPLE) {
      activity.intent = Intent(Intent.ACTION_MAIN)
    }
    // Clear stale downloaded update APKs, legacy filesDir/preview_cache, and >24h leftover copies.
    quickExecutor.execute {
      try {
        val ctx = activity.applicationContext
        val updatesDir = File(ctx.cacheDir, "updates")
        if (updatesDir.exists()) {
          updatesDir.deleteRecursively()
        }
        val legacyPreviewDir = File(ctx.filesDir, "preview_cache")
        if (legacyPreviewDir.exists()) {
          legacyPreviewDir.deleteRecursively()
        }
        val cutoff = System.currentTimeMillis() - 24L * 60L * 60L * 1000L
        val stagingDir = File(ctx.filesDir, "shared_incoming")
        if (stagingDir.exists()) {
          stagingDir.listFiles()?.forEach { f ->
            if (f.isFile && f.lastModified() < cutoff) {
              f.delete()
            }
          }
        }
        val previewDir = File(ctx.cacheDir, "preview_cache")
        if (previewDir.exists()) {
          previewDir.listFiles()?.forEach { f ->
            if (f.isFile && f.lastModified() < cutoff) {
              f.delete()
            }
          }
        }
      } catch (_: Throwable) {
        // Ignore cleanup errors.
      }
    }
  }

  override fun onNewIntent(intent: Intent) {
    stageIntent(activity, intent)
    intent.getStringExtra("open_peer_id")?.let { pid ->
      setPendingOpenPeer(pid)
      intent.removeExtra("open_peer_id")
    }
    if (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE) {
      activity.intent = Intent(Intent.ACTION_MAIN)
    }
  }

  @Command
  fun takePendingOpenPeer(invoke: Invoke) {
    val pid = pendingOpenPeerId
    pendingOpenPeerId = null
    invoke.resolve(JSObject().apply {
      put("peerId", pid)
    })
  }

  @Command
  fun getBatteryStatus(invoke: Invoke) {
    try {
      val ctx = activity.applicationContext
      val pm = ctx.getSystemService(Context.POWER_SERVICE) as? PowerManager
      val powerSaveMode = pm?.isPowerSaveMode ?: false
      val ignoringOptimizations = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
        pm?.isIgnoringBatteryOptimizations(ctx.packageName) ?: true
      } else {
        true
      }
      val battIntent = ctx.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
      val status = battIntent?.getIntExtra(BatteryManager.EXTRA_STATUS, -1) ?: -1
      val isCharging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL
      invoke.resolve(JSObject().apply {
        put("powerSaveMode", powerSaveMode)
        put("ignoringOptimizations", ignoringOptimizations)
        put("isCharging", isCharging)
      })
    } catch (t: Throwable) {
      invoke.resolve(JSObject().apply {
        put("powerSaveMode", false)
        put("ignoringOptimizations", false)
        put("isCharging", false)
      })
    }
  }

  @Command
  fun scheduleChargingSync(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(ChargingSyncArgs::class.java)
      ChargingSyncJobService.schedule(activity.applicationContext, args.enabled)
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Charging sync error: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun getTempCacheSize(invoke: Invoke) {
    quickExecutor.execute {
      val ctx = activity.applicationContext
      // preview_cache is reported directly by Rust's storageStats.preview_cache_bytes (same cacheDir/preview_cache path).
      val total = dirSizeBytes(File(ctx.cacheDir, "updates")) +
        dirSizeBytes(File(ctx.filesDir, "shared_incoming"))
      invoke.resolve(JSObject().apply { put("bytes", total) })
    }
  }

  @Command
  fun clearTempCache(invoke: Invoke) {
    quickExecutor.execute {
      val ctx = activity.applicationContext
      var freed = 0L
      val updatesDir = File(ctx.cacheDir, "updates")
      if (updatesDir.exists()) {
        freed += dirSizeBytes(updatesDir)
        updatesDir.deleteRecursively()
      }
      val stagingDir = File(ctx.filesDir, "shared_incoming")
      if (stagingDir.exists()) {
        val cutoff = System.currentTimeMillis() - 5_000L
        stagingDir.listFiles()?.forEach { f ->
          if (f.isFile && f.lastModified() < cutoff) {
            val len = f.length()
            if (f.delete()) freed += len
          }
        }
      }
      invoke.resolve(JSObject().apply { put("bytesFreed", freed) })
    }
  }

  @Command
  fun setBackgroundListen(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(BackgroundListenArgs::class.java)
      TransferForegroundService.setBackgroundListen(activity.applicationContext, args.enabled)
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Background listen update failed: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun showIncomingNotification(invoke: Invoke) {
    try {
      if (MainActivity.isForeground) {
        invoke.resolve(JSObject().apply { put("ok", true) })
        return
      }
      val ctx = activity.applicationContext
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
        ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
      ) {
        invoke.resolve(JSObject().apply { put("ok", false) })
        return
      }
      val args = invoke.parseArgs(NotifyMessageArgs::class.java)
      val title = args.title?.takeIf { it.isNotBlank() } ?: "Super Send"
      val body = args.body?.takeIf { it.isNotBlank() } ?: "New encrypted message"
      val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        ?: run {
          invoke.resolve(JSObject().apply { put("ok", false) })
          return
        }
      val channelId = "localinbox_messages"
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        val channel = NotificationChannel(
          channelId,
          "Incoming Messages & Files",
          NotificationManager.IMPORTANCE_HIGH
        ).apply {
          description = "Notifies when paired devices send messages or files"
        }
        nm.createNotificationChannel(channel)
      }
      val openIntent = Intent(ctx, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        if (!args.peerId.isNullOrBlank()) {
          putExtra("open_peer_id", args.peerId)
        }
      }
      val pendingFlags = PendingIntent.FLAG_UPDATE_CURRENT or
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) PendingIntent.FLAG_IMMUTABLE else 0
      val reqCode = ((args.peerId ?: title).hashCode() and 0x0fffffff) + 4202
      val pi = PendingIntent.getActivity(ctx, reqCode, openIntent, pendingFlags)
      val notifId = ((args.peerId ?: title).hashCode() and 0x0fffffff) + 5000
      val notif = NotificationCompat.Builder(ctx, channelId)
        .setSmallIcon(R.drawable.ic_stat_supersend)
        .setContentTitle(title)
        .setContentText(body)
        .setStyle(NotificationCompat.BigTextStyle().bigText(body))
        .setAutoCancel(true)
        .setPriority(NotificationCompat.PRIORITY_HIGH)
        .setCategory(NotificationCompat.CATEGORY_MESSAGE)
        .setContentIntent(pi)
        .build()
      nm.notify(notifId, notif)
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.resolve(JSObject().apply { put("ok", false) })
    }
  }

  @Command
  fun openBatterySettings(invoke: Invoke) {
    try {
      val ctx = activity.applicationContext
      val intent = Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS).apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      try {
        activity.startActivity(intent)
      } catch (_: Throwable) {
        val fallback = Intent(
          Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
          Uri.parse("package:${ctx.packageName}")
        ).apply {
          addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        activity.startActivity(fallback)
      }
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Failed to open battery settings: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun openSavedUri(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(OpenSavedUriArgs::class.java)
      val raw = args.uriOrPath?.trim().orEmpty()
      if (raw.isEmpty()) {
        invoke.reject("No file path or URI provided")
        return
      }
      val ctx = activity.applicationContext
      val uri: Uri = if (raw.startsWith("content://")) {
        Uri.parse(raw)
      } else {
        val file = File(raw)
        if (!file.exists()) {
          invoke.reject("File no longer exists")
          return
        }
        FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", file)
      }
      val ext = raw.substringAfterLast('.', "").lowercase()
      val inferredMime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
      val mime = args.mimeType?.takeIf { it.isNotBlank() && it != "application/octet-stream" }
        ?: ctx.contentResolver.getType(uri)
        ?: inferredMime
        ?: "*/*"
      val viewIntent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, mime)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      activity.startActivity(Intent.createChooser(viewIntent, "Open with").apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      })
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Could not open file: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun shareSavedUri(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(OpenSavedUriArgs::class.java)
      val raw = args.uriOrPath?.trim().orEmpty()
      if (raw.isEmpty()) {
        invoke.reject("No file path or URI provided")
        return
      }
      val ctx = activity.applicationContext
      val uri: Uri = if (raw.startsWith("content://")) {
        Uri.parse(raw)
      } else {
        val file = File(raw)
        if (!file.exists()) {
          invoke.reject("File no longer exists")
          return
        }
        FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", file)
      }
      val ext = raw.substringAfterLast('.', "").lowercase()
      val inferredMime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
      val mime = args.mimeType?.takeIf { it.isNotBlank() && it != "application/octet-stream" }
        ?: ctx.contentResolver.getType(uri)
        ?: inferredMime
        ?: "*/*"
      val shareIntent = Intent(Intent.ACTION_SEND).apply {
        type = mime
        putExtra(Intent.EXTRA_STREAM, uri)
        clipData = ClipData.newRawUri("", uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      val chooser = Intent.createChooser(shareIntent, "Share file").apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      activity.startActivity(chooser)
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Could not share file: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun pickSaveDirectory(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(PickSaveDirArgs::class.java)
      pendingPrevTreeUri = args.previousTreeUri
      val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
        addFlags(
          Intent.FLAG_GRANT_READ_URI_PERMISSION or
            Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
            Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
        )
      }
      startActivityForResult(invoke, intent, "onSaveDirPicked")
    } catch (t: Throwable) {
      invoke.reject("Could not open folder picker: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @ActivityCallback
  fun onSaveDirPicked(invoke: Invoke, result: ActivityResult) {
    if (result.resultCode != Activity.RESULT_OK) {
      invoke.resolve(JSObject().apply { put("cancelled", true) })
      return
    }
    val treeUri = result.data?.data
    if (treeUri == null) {
      invoke.resolve(JSObject().apply { put("cancelled", true) })
      return
    }
    try {
      val resolver = activity.applicationContext.contentResolver
      val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
      resolver.takePersistableUriPermission(treeUri, flags)

      val prev = pendingPrevTreeUri
      pendingPrevTreeUri = null
      if (!prev.isNullOrBlank() && prev != treeUri.toString()) {
        try {
          resolver.releasePersistableUriPermission(Uri.parse(prev), flags)
        } catch (_: Throwable) {
          // Best-effort release to avoid leaking Android's persistable URI slots.
        }
      }

      val label = resolveTreeLabel(activity.applicationContext, treeUri)
      invoke.resolve(JSObject().apply {
        put("cancelled", false)
        put("treeUri", treeUri.toString())
        put("label", label)
      })
    } catch (t: Throwable) {
      invoke.reject("Could not save folder permission: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun releaseSaveDirectory(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(ReleaseSaveDirArgs::class.java)
      val prev = args.treeUri
      if (!prev.isNullOrBlank()) {
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        try {
          activity.applicationContext.contentResolver.releasePersistableUriPermission(Uri.parse(prev), flags)
        } catch (_: Throwable) {
          // Ignore if already revoked.
        }
      }
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.resolve(JSObject().apply { put("ok", true) })
    }
  }

  @Command
  fun exportToTreeUri(invoke: Invoke) {
    val args = try {
      invoke.parseArgs(ExportToTreeUriArgs::class.java)
    } catch (t: Throwable) {
      invoke.reject("Invalid export args: ${t.message ?: t.javaClass.simpleName}")
      return
    }
    val tempPath = args.tempPath?.trim().orEmpty()
    val fileName = sanitizeDisplayName(args.fileName ?: "file")
    val mime = args.mimeType?.takeIf { it.isNotBlank() } ?: "application/octet-stream"
    val treeUriStr = args.treeUri?.trim().orEmpty()
    if (tempPath.isEmpty() || treeUriStr.isEmpty()) {
      invoke.reject("Missing tempPath or treeUri")
      return
    }

    val ctx = activity.applicationContext
    ioExecutor.execute {
      try {
        val srcFile = File(tempPath)
        if (!srcFile.exists() || !srcFile.isFile) {
          invoke.reject("Temp export file not found")
          return@execute
        }
        val resolver = ctx.contentResolver
        val treeUri = Uri.parse(treeUriStr)
        val treeDocId = DocumentsContract.getTreeDocumentId(treeUri)
        val parentDocUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, treeDocId)
        val docUri = DocumentsContract.createDocument(resolver, parentDocUri, mime, fileName)
          ?: run {
            invoke.reject("Could not create document in selected folder")
            return@execute
          }
        resolver.openOutputStream(docUri)?.use { out ->
          FileInputStream(srcFile).use { input ->
            val buf = ByteArray(COPY_BUFFER_BYTES)
            while (true) {
              val read = input.read(buf)
              if (read <= 0) break
              out.write(buf, 0, read)
            }
            out.flush()
          }
        } ?: run {
          invoke.reject("Could not open output stream for selected folder")
          return@execute
        }
        invoke.resolve(JSObject().apply { put("contentUri", docUri.toString()) })
      } catch (t: Throwable) {
        invoke.reject("SAF export failed: ${t.message ?: t.javaClass.simpleName}")
      }
    }
  }

  @Command
  fun exportJsonDocument(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(ExportJsonArgs::class.java)
      val fileName = sanitizeDisplayName(args.fileName ?: "super-send-chats.json")
      pendingJsonContent = args.content ?: "[]"
      val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        type = "application/json"
        putExtra(Intent.EXTRA_TITLE, fileName)
      }
      startActivityForResult(invoke, intent, "onJsonExportPicked")
    } catch (t: Throwable) {
      pendingJsonContent = null
      invoke.reject("Could not open save dialog: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @ActivityCallback
  fun onJsonExportPicked(invoke: Invoke, result: ActivityResult) {
    val payload = pendingJsonContent ?: "[]"
    pendingJsonContent = null
    if (result.resultCode != Activity.RESULT_OK) {
      invoke.resolve(JSObject().apply {
        put("saved", false)
        put("cancelled", true)
      })
      return
    }
    val uri = result.data?.data
    if (uri == null) {
      invoke.resolve(JSObject().apply {
        put("saved", false)
        put("cancelled", true)
      })
      return
    }
    val ctx = activity.applicationContext
    ioExecutor.execute {
      try {
        ctx.contentResolver.openOutputStream(uri)?.use { out ->
          out.write(payload.toByteArray(Charsets.UTF_8))
          out.flush()
        } ?: run {
          invoke.reject("Could not open output stream")
          return@execute
        }
        invoke.resolve(JSObject().apply {
          put("saved", true)
          put("cancelled", false)
          put("uri", uri.toString())
        })
      } catch (t: Throwable) {
        invoke.reject("Failed to write JSON export: ${t.message ?: t.javaClass.simpleName}")
      }
    }
  }

  private fun resolveTreeLabel(context: Context, treeUri: Uri): String {
    try {
      val docId = DocumentsContract.getTreeDocumentId(treeUri)
      val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
      context.contentResolver.query(
        docUri,
        arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
        null,
        null,
        null
      )?.use { cursor ->
        if (cursor.moveToFirst()) {
          val idx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
          val name = if (idx >= 0) cursor.getString(idx) else null
          if (!name.isNullOrBlank()) return name
        }
      }
    } catch (_: Throwable) {
      // Fall back to URI segment below.
    }
    val last = try {
      DocumentsContract.getTreeDocumentId(treeUri)
    } catch (_: Throwable) {
      treeUri.lastPathSegment ?: "Selected Folder"
    }
    return last.substringAfter(':').ifBlank { last }
  }

  private fun dirSizeBytes(dir: File): Long {
    if (!dir.exists()) return 0L
    var total = 0L
    dir.walkTopDown().forEach { f ->
      if (f.isFile) total += f.length()
    }
    return total
  }

  @Command
  fun getOrCreateIdentityKey(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(IdentityKeyArgs::class.java)
      val hexSeed = synchronized(keyLock) {
        loadOrCreateWrappedSeedHex(activity.applicationContext, args.legacySeedHex)
      }
      val ret = JSObject().apply {
        put("seedHex", hexSeed)
      }
      invoke.resolve(ret)
    } catch (t: Throwable) {
      invoke.reject("Android Keystore identity key error: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun stageContentUri(invoke: Invoke) {
    val args = try {
      invoke.parseArgs(StageUriArgs::class.java)
    } catch (t: Throwable) {
      invoke.reject("Invalid URI args: ${t.message ?: t.javaClass.simpleName}")
      return
    }
    val rawUri = args.uri?.trim().orEmpty()
    if (rawUri.isEmpty()) {
      invoke.reject("URI is empty")
      return
    }
    val appCtx = activity.applicationContext
    ioExecutor.execute {
      try {
        val uri = Uri.parse(rawUri)
        val mimeFallback = appCtx.contentResolver.getType(uri) ?: "application/octet-stream"
        val staged = copyUriToStaging(appCtx, uri, mimeFallback)
        if (staged != null) {
          invoke.resolve(staged)
        } else {
          invoke.reject("Failed to copy selected file from content URI")
        }
      } catch (t: Throwable) {
        invoke.reject("Failed to stage file: ${t.message ?: t.javaClass.simpleName}")
      }
    }
  }

  @Command
  fun takePendingShares(invoke: Invoke) {
    val arr = JSArray()
    synchronized(shareLock) {
      while (pendingShares.isNotEmpty()) {
        arr.put(pendingShares.removeFirst())
      }
    }
    val ret = JSObject().apply {
      put("items", arr)
    }
    invoke.resolve(ret)
  }

  @Command
  fun setTransferActive(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(TransferStateArgs::class.java)
      val appCtx = activity.applicationContext
      if (args.active && args.activeCount > 0) {
        TransferForegroundService.startOrUpdate(
          appCtx,
          args.activeCount,
          args.label,
          args.bytesDone,
          args.totalBytes,
          args.speedBps,
          args.attachmentId
        )
      } else {
        TransferForegroundService.stop(appCtx)
      }
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Foreground service update failed: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun getAppVersion(invoke: Invoke) {
    try {
      val ctx = activity.applicationContext
      val info = getInstalledPackageInfo(ctx)
      val certHex = extractCertSha256(info)
      val abi = Build.SUPPORTED_ABIS.firstOrNull() ?: "arm64-v8a"
      val ret = JSObject().apply {
        put("versionName", info.versionName ?: "0.0.0")
        put("versionCode", PackageInfoCompat.getLongVersionCode(info))
        put("abi", abi)
        put("certSha256", certHex)
        put("updatesDir", File(ctx.cacheDir, "updates").absolutePath)
      }
      invoke.resolve(ret)
    } catch (t: Throwable) {
      invoke.reject("Failed to read app version: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun canInstallUpdates(invoke: Invoke) {
    val allowed = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      activity.packageManager.canRequestPackageInstalls()
    } else {
      true
    }
    invoke.resolve(JSObject().apply { put("allowed", allowed) })
  }

  @Command
  fun openInstallPermissionSettings(invoke: Invoke) {
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        val intent = Intent(
          Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
          Uri.parse("package:${activity.packageName}")
        ).apply {
          addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        activity.startActivity(intent)
      }
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Failed to open install permission settings: ${t.message ?: t.javaClass.simpleName}")
    }
  }

  @Command
  fun installApk(invoke: Invoke) {
    val args = invoke.parseArgs(InstallApkArgs::class.java)
    val apkPath = args.path
    if (apkPath.isNullOrBlank()) {
      invoke.reject("No APK path provided")
      return
    }
    val ctx = activity.applicationContext
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !ctx.packageManager.canRequestPackageInstalls()) {
      invoke.reject("Install unknown apps permission is not granted")
      return
    }

    ioExecutor.execute {
      try {
        val updatesRoot = File(ctx.cacheDir, "updates").canonicalFile
        val apkFile = File(apkPath).canonicalFile
        if (!apkFile.exists() || !apkFile.isFile) {
          invoke.reject("Update APK not found")
          return@execute
        }
        val rootPrefix = updatesRoot.path + File.separator
        if (!apkFile.path.startsWith(rootPrefix)) {
          invoke.reject("Update APK path is outside cache/updates")
          return@execute
        }

        val installed = getInstalledPackageInfo(ctx)
        val installedCode = PackageInfoCompat.getLongVersionCode(installed)
        val installedCert = extractCertSha256(installed)

        val archive = getArchivePackageInfo(ctx, apkFile.path)
          ?: run {
            invoke.reject("Downloaded file is not a valid Android APK")
            return@execute
          }
        if (archive.packageName != ctx.packageName) {
          invoke.reject("Package name mismatch: ${archive.packageName}")
          return@execute
        }
        val archiveCode = PackageInfoCompat.getLongVersionCode(archive)
        if (archiveCode <= installedCode) {
          invoke.reject("Refusing downgrade/same version ($archiveCode <= $installedCode)")
          return@execute
        }
        if (args.expectedVersionCode > 0L && archiveCode != args.expectedVersionCode) {
          invoke.reject("APK versionCode mismatch ($archiveCode != ${args.expectedVersionCode})")
          return@execute
        }
        val archiveCert = extractCertSha256(archive)
        if (archiveCert == null || installedCert == null || !archiveCert.equals(installedCert, ignoreCase = true)) {
          invoke.reject("Signing certificate does not match installed app")
          return@execute
        }
        if (!args.expectedCertSha256.isNullOrBlank() && !archiveCert.equals(args.expectedCertSha256, ignoreCase = true)) {
          invoke.reject("Signing certificate does not match expected fingerprint")
          return@execute
        }

        val installer = ctx.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(ctx.packageName)
        params.setSize(apkFile.length())
        val sessionId = installer.createSession(params)

        installer.openSession(sessionId).use { session ->
          session.openWrite("supersend-update", 0, apkFile.length()).use { out ->
            FileInputStream(apkFile).use { input ->
              val buf = ByteArray(COPY_BUFFER_BYTES)
              while (true) {
                val read = input.read(buf)
                if (read <= 0) break
                out.write(buf, 0, read)
              }
            }
            session.fsync(out)
          }

          val resultIntent = Intent(ctx, UpdateInstallReceiver::class.java).apply {
            action = UpdateInstallReceiver.ACTION_INSTALL_RESULT
          }
          val mutFlag = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
          val pendingIntent = PendingIntent.getBroadcast(
            ctx,
            sessionId,
            resultIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or mutFlag
          )
          session.commit(pendingIntent.intentSender)
        }

        invoke.resolve(JSObject().apply { put("ok", true) })
      } catch (t: Throwable) {
        invoke.reject("Failed to launch APK installer: ${t.message ?: t.javaClass.simpleName}")
      }
    }
  }

  @Suppress("DEPRECATION")
  private fun getInstalledPackageInfo(context: Context): PackageInfo {
    val pm = context.packageManager
    val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
      PackageManager.GET_SIGNING_CERTIFICATES or PackageManager.GET_SIGNATURES
    } else {
      PackageManager.GET_SIGNATURES
    }
    return pm.getPackageInfo(context.packageName, flags)
  }

  @Suppress("DEPRECATION")
  private fun getArchivePackageInfo(context: Context, apkPath: String): PackageInfo? {
    val pm = context.packageManager
    val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
      PackageManager.GET_SIGNING_CERTIFICATES or PackageManager.GET_SIGNATURES
    } else {
      PackageManager.GET_SIGNATURES
    }
    return pm.getPackageArchiveInfo(apkPath, flags)
  }

  @Suppress("DEPRECATION")
  private fun extractCertSha256(info: PackageInfo): String? {
    val sigBytes = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
      val si = info.signingInfo
      val fromSigningInfo = when {
        si == null -> null
        si.hasMultipleSigners() -> si.apkContentsSigners?.firstOrNull()?.toByteArray()
        else -> si.signingCertificateHistory?.firstOrNull()?.toByteArray()
      }
      fromSigningInfo ?: info.signatures?.firstOrNull()?.toByteArray()
    } else {
      info.signatures?.firstOrNull()?.toByteArray()
    } ?: return null

    val digest = MessageDigest.getInstance("SHA-256").digest(sigBytes)
    return digest.toHex()
  }

  private fun loadOrCreateWrappedSeedHex(context: Context, legacySeedHex: String?): String {
    val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    val existingCt = prefs.getString(PREF_CIPHERTEXT, null)
    val existingIv = prefs.getString(PREF_IV, null)

    if (existingCt != null && existingIv != null) {
      // Never silently regenerate a key when encrypted prefs already exist.
      val key = getOrCreateKeystoreAesKey(createIfMissing = false)
        ?: throw IllegalStateException("Keystore wrap key missing while wrapped identity exists")
      val cipher = Cipher.getInstance("AES/GCM/NoPadding")
      val iv = Base64.decode(existingIv, Base64.NO_WRAP)
      val ct = Base64.decode(existingCt, Base64.NO_WRAP)
      cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, iv))
      val plain = cipher.doFinal(ct)
      if (plain.size != 32) {
        throw IllegalStateException("Decrypted identity seed has invalid length: ${plain.size}")
      }
      return plain.toHex()
    }

    val seedBytes = decodeValidSeedHex(legacySeedHex) ?: ByteArray(32).also { SecureRandom().nextBytes(it) }
    val key = getOrCreateKeystoreAesKey(createIfMissing = true)
      ?: throw IllegalStateException("Failed to create AndroidKeyStore wrap key")
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    cipher.init(Cipher.ENCRYPT_MODE, key)
    val ct = cipher.doFinal(seedBytes)
    val iv = cipher.iv

    val ok = prefs.edit()
      .putString(PREF_CIPHERTEXT, Base64.encodeToString(ct, Base64.NO_WRAP))
      .putString(PREF_IV, Base64.encodeToString(iv, Base64.NO_WRAP))
      .commit()
    if (!ok) {
      throw IllegalStateException("Failed to persist wrapped identity seed")
    }
    return seedBytes.toHex()
  }

  private fun getOrCreateKeystoreAesKey(createIfMissing: Boolean): SecretKey? {
    val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
    val existing = ks.getKey(KEY_ALIAS, null) as? SecretKey
    if (existing != null) return existing
    if (!createIfMissing) return null

    val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
    val spec = KeyGenParameterSpec.Builder(
      KEY_ALIAS,
      KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    )
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .setRandomizedEncryptionRequired(true)
      .build()
    gen.init(spec)
    return gen.generateKey()
  }

  private fun decodeValidSeedHex(hex: String?): ByteArray? {
    val trimmed = hex?.trim() ?: return null
    if (trimmed.length != 64) return null
    return try {
      ByteArray(32) { i ->
        trimmed.substring(i * 2, i * 2 + 2).toInt(16).toByte()
      }
    } catch (_: Throwable) {
      null
    }
  }

  private fun ByteArray.toHex(): String {
    val chars = CharArray(size * 2)
    val digits = "0123456789abcdef"
    for (i in indices) {
      val v = this[i].toInt() and 0xff
      chars[i * 2] = digits[v ushr 4]
      chars[i * 2 + 1] = digits[v and 0x0f]
    }
    return String(chars)
  }
}
