package com.multizone.desktop

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.util.Base64
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.notification.NOTIFICATION_INTENT_KEY
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class OpenArgs {
  lateinit var url: String
}

/**
 * What the app was opened for, handed to the page (share_intake.rs): a share from another app's share sheet, or a launcher
 * shortcut. `take` returns it once and forgets it, so a page that reloads does not repeat a share.
 */
@TauriPlugin
class ShareIntakePlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun take(invoke: Invoke) {
    val i = MainActivity.pending
    MainActivity.pending = null
    if (i == null) { invoke.resolve(JSObject()); return }
    // Reading the shared files is disk work; keep it off the caller's thread.
    Thread {
      try {
        invoke.resolve(describe(i))
      } catch (e: Exception) {
        invoke.reject(e.message ?: "could not read the shared content")
      }
    }.start()
  }

  /** A web page, in the phone's browser (`open_path`): this app's own WebView would load it in the app's place. */
  @Command
  fun openUrl(invoke: Invoke) {
    try {
      activity.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(invoke.parseArgs(OpenArgs::class.java).url)))
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject("no app on this phone opens that link")
    }
  }

  private fun describe(i: Intent): JSObject {
    val out = JSObject()
    // A tapped notice: its id is its chat's (phone_notify.rs::chat_note_id), which the page looks up.
    if (i.hasExtra(NOTIFICATION_INTENT_KEY)) return out.put("action", "notice").put("note", i.getIntExtra(NOTIFICATION_INTENT_KEY, 0))
    when (i.action) {
      ACTION_NEW_CHAT -> out.put("action", "chat")
      ACTION_NEW_BOARD -> out.put("action", "board")
      // multizone://install?url=… (the page checks it and shows the pack's preview); the pairing link is not this.
      Intent.ACTION_VIEW -> if (i.data?.host == "install") { out.put("action", "install"); out.put("text", i.dataString ?: "") }
      else -> {
        out.put("action", "share")
        out.put("text", i.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString() ?: "")
        out.put("subject", i.getStringExtra(Intent.EXTRA_SUBJECT) ?: "")
        val files = JSArray()
        var skipped = 0
        var total = 0L
        for (uri in streams(i)) {
          // Several files at once would still run the page out of memory: past MAX_TOTAL the rest are skipped.
          val f = if (total > MAX_TOTAL) null else read(uri)
          if (f == null) skipped++ else { files.put(f); total += f.getString("b64")?.length ?: 0 }
        }
        out.put("files", files)
        out.put("skipped", skipped)
      }
    }
    return out
  }

  @Suppress("DEPRECATION")
  private fun streams(i: Intent): List<Uri> {
    if (i.action == Intent.ACTION_SEND_MULTIPLE) {
      val l = if (Build.VERSION.SDK_INT >= 33) i.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
              else i.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
      return l ?: emptyList()
    }
    val u = if (Build.VERSION.SDK_INT >= 33) i.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
            else i.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
    return listOfNotNull(u)
  }

  /** One shared file as {name, mime, b64}; null when it cannot be read or is too big for the page to take. */
  private fun read(uri: Uri): JSObject? {
    val cr = activity.contentResolver
    return try {
      var name = uri.lastPathSegment ?: "shared"
      cr.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
        if (c.moveToFirst()) {
          c.getString(0)?.let { name = it }
          if (!c.isNull(1) && c.getLong(1) > MAX_BYTES) return null
        }
      }
      // Read at most one byte past the limit: a huge PDF must not be loaded whole just to be refused (out of memory).
      val buf = java.io.ByteArrayOutputStream()
      cr.openInputStream(uri)?.use { ins ->
        val chunk = ByteArray(64 * 1024)
        while (true) {
          val n = ins.read(chunk)
          if (n < 0) break
          buf.write(chunk, 0, n)
          if (buf.size() > MAX_BYTES) return null
        }
      } ?: return null
      val bytes = buf.toByteArray()
      JSObject().put("name", name).put("mime", cr.getType(uri) ?: "").put("b64", Base64.encodeToString(bytes, Base64.NO_WRAP))
    } catch (_: Exception) { null }
  }

  companion object {
    const val ACTION_NEW_CHAT = "com.multizone.desktop.NEW_CHAT"
    const val ACTION_NEW_BOARD = "com.multizone.desktop.NEW_BOARD"
    // The page holds a file as a data URL; past this a phone's WebView runs out of memory.
    const val MAX_BYTES = 25 * 1024 * 1024
    const val MAX_TOTAL = 40L * 1024 * 1024 // base64 characters, over all the files of one share
  }
}
