package com.multizone.desktop

import android.Manifest
import android.app.Activity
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
import android.os.IBinder
import android.os.PowerManager
import android.webkit.JavascriptInterface
import android.webkit.WebView

/**
 * Keeps the app's own backend (the phone runs it in-process) alive while a chat is working.
 *
 * With the screen off Android freezes a backgrounded app within minutes, which cut the model's stream and left
 * the chat stuck. While at least one run, stream or tool call is active the page tells this service
 * (`window.MzKeepAlive.set(n)`); it then holds a foreground service with an ongoing notification and a partial
 * wake lock, and lets go when n is 0. Both are also released after [MAX_MS] without an update, so a page that
 * died mid-run cannot hold the phone awake for good.
 */
class KeepAliveService : Service() {
  private var wake: PowerManager.WakeLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    when (intent?.action) {
      ACTION_STOP_ALL -> {
        // "Stop" in the notification: the page owns the runs, so it is the one asked to stop them.
        webView?.post { webView?.evaluateJavascript("window.__mzStopAll && window.__mzStopAll()", null) }
        return START_NOT_STICKY
      }
      ACTION_END -> { end(); return START_NOT_STICKY }
    }
    val n = intent?.getIntExtra(EXTRA_COUNT, 1) ?: 1
    val notification = build(n)
    if (Build.VERSION.SDK_INT >= 29) startForeground(NOTE_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
    else startForeground(NOTE_ID, notification)
    val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
    val lock = wake ?: pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "multizone:run").also { it.setReferenceCounted(false); wake = it }
    lock.acquire(MAX_MS) // re-acquiring replaces the timeout: every update from the page extends it
    return START_NOT_STICKY
  }

  private fun build(n: Int): Notification {
    val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    if (Build.VERSION.SDK_INT >= 26) {
      mgr.createNotificationChannel(NotificationChannel(CHANNEL, "Chats working", NotificationManager.IMPORTANCE_LOW))
    }
    val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    val stop = PendingIntent.getService(this, 1, Intent(this, KeepAliveService::class.java).setAction(ACTION_STOP_ALL), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    val b = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, CHANNEL) else @Suppress("DEPRECATION") Notification.Builder(this)
    return b.setSmallIcon(android.R.drawable.stat_notify_sync)
      .setContentTitle(if (n == 1) "MultiZone is working on a chat" else "MultiZone is working on $n chats")
      .setContentText("Tap to open")
      .setOngoing(true).setOnlyAlertOnce(true)
      .setContentIntent(open)
      .addAction(Notification.Action.Builder(null, "Stop", stop).build())
      .build()
  }

  private fun end() {
    wake?.let { if (it.isHeld) it.release() }
    wake = null
    stopForeground(STOP_FOREGROUND_REMOVE)
    stopSelf()
  }

  override fun onDestroy() {
    wake?.let { if (it.isHeld) it.release() }
    super.onDestroy()
  }

  companion object {
    const val ACTION_STOP_ALL = "com.multizone.desktop.STOP_ALL"
    const val ACTION_END = "com.multizone.desktop.END"
    const val EXTRA_COUNT = "count"
    private const val CHANNEL = "work"
    private const val NOTE_ID = 7
    private const val MAX_MS = 30L * 60 * 1000
    @Volatile var webView: WebView? = null
  }
}

/** What the page calls: `window.MzKeepAlive.set(n)` with the number of chats working. */
class KeepAliveBridge(private val activity: Activity) {
  private var asked = false

  @JavascriptInterface
  fun set(n: Int) {
    val i = Intent(activity, KeepAliveService::class.java)
    if (n <= 0) { i.action = KeepAliveService.ACTION_END; activity.startService(i); return }
    // Android 13+: the ongoing notification needs this, asked once and only when there is work to show. The service runs
    // either way; without it the notification is just hidden.
    if (!asked && Build.VERSION.SDK_INT >= 33 && activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
      asked = true
      activity.runOnUiThread { activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 71) }
    }
    i.putExtra(KeepAliveService.EXTRA_COUNT, n)
    activity.startForegroundService(i)
  }
}
