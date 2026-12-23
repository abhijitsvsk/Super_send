package dev.localinbox.app

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.webkit.WebView
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream
import java.lang.ref.WeakReference
import java.security.KeyStore
import java.security.SecureRandom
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
}

@TauriPlugin
class LocalInboxPlugin(private val activity: Activity) : Plugin(activity) {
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
    private val stagingExecutor = Executors.newSingleThreadExecutor()

    @Volatile
    private var activeWebView: WeakReference<WebView>? = null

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
        stagingExecutor.execute {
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
    if (activity.intent?.action == Intent.ACTION_SEND || activity.intent?.action == Intent.ACTION_SEND_MULTIPLE) {
      activity.intent = Intent(Intent.ACTION_MAIN)
    }
  }

  override fun onNewIntent(intent: Intent) {
    stageIntent(activity, intent)
    if (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE) {
      activity.intent = Intent(Intent.ACTION_MAIN)
    }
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
        TransferForegroundService.startOrUpdate(appCtx, args.activeCount, args.label)
      } else {
        TransferForegroundService.stop(appCtx)
      }
      invoke.resolve(JSObject().apply { put("ok", true) })
    } catch (t: Throwable) {
      invoke.reject("Foreground service update failed: ${t.message ?: t.javaClass.simpleName}")
    }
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
