package com.multizone.desktop

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class WatchArgs {
  lateinit var channel: Channel
}

@InvokeArg
class KeepAliveArgs {
  var count: Int = 0
}

/** The Rust backend's way to the foreground service: `set { count }` with the number of runs working (keep_alive.rs). */
@TauriPlugin
class KeepAlivePlugin(private val activity: Activity) : Plugin(activity) {
  private var asked = false

  /** Called once by the backend: where to say that the background time ran out. */
  @Command
  fun watch(invoke: Invoke) {
    val channel = invoke.parseArgs(WatchArgs::class.java).channel
    KeepAliveService.outOfTime = { channel.send(JSObject()) }
    invoke.resolve()
  }

  @Command
  fun set(invoke: Invoke) {
    val n = invoke.parseArgs(KeepAliveArgs::class.java).count
    val i = Intent(activity, KeepAliveService::class.java)
    if (n <= 0) {
      i.action = KeepAliveService.ACTION_END
      try { activity.startService(i) } catch (_: Exception) { /* not running, nothing to end */ }
      invoke.resolve()
      return
    }
    // Android 13+: the ongoing notification needs this, asked once and only when there is work to show. The service runs
    // either way; without it the notification is just hidden.
    if (!asked && Build.VERSION.SDK_INT >= 33 && activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
      asked = true
      activity.runOnUiThread { activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 71) }
    }
    i.putExtra(KeepAliveService.EXTRA_COUNT, n)
    // Android 12+ refuses this from the background: say so (the backend retries on its next change) rather than throw.
    try { activity.startForegroundService(i) } catch (e: Exception) { invoke.reject(e.message ?: "could not start the service"); return }
    invoke.resolve()
  }
}
