package com.multizone.desktop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager

/**
 * Keeps the app's own backend (the phone runs it in-process) alive while a chat is working.
 *
 * With the screen off Android freezes a backgrounded app within minutes, which cut the model's stream and left
 * the chat stuck. The backend (keep_alive.rs, through [KeepAlivePlugin]) tells this service how many runs are
 * active: at least one holds a foreground service with an ongoing notification and a partial wake lock, none lets
 * go. Both are also released after [MAX_MS] without an update, so nothing can hold the phone awake for good.
 *
 * The type is dataSync (moving data to and from a server), which Android 15 allows 6 hours in 24 while the app is in
 * the background; opening the app starts the count again. [onTimeout] ends tidily: a service that does not stop
 * within seconds of it crashes the app.
 */
class KeepAliveService : Service() {
  private var wake: PowerManager.WakeLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    when (intent?.action) {
      ACTION_END -> { end(); return START_NOT_STICKY }
    }
    val n = intent?.getIntExtra(EXTRA_COUNT, 1) ?: 1
    val notification = build(n)
    try {
      if (Build.VERSION.SDK_INT >= 29) startForeground(NOTE_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
      else startForeground(NOTE_ID, notification)
    } catch (e: IllegalStateException) { // Android 15: today's background time is already used up
      paused()
      return START_NOT_STICKY
    }
    val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
    val lock = wake ?: pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "multizone:run").also { it.setReferenceCounted(false); wake = it }
    lock.acquire(MAX_MS) // re-acquiring replaces the timeout: every update from the page extends it
    return START_NOT_STICKY
  }

  /** Android 15+: the 6 hours are used up. */
  override fun onTimeout(startId: Int, fgsType: Int) = paused()

  private fun paused() {
    outOfTime?.invoke()
    // Stay awake a little while the runs save and stop; the lock lets itself go.
    wake?.acquire(30_000)
    wake = null
    val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    if (Build.VERSION.SDK_INT >= 26) mgr.createNotificationChannel(NotificationChannel(PAUSED_CHANNEL, "Chats paused", NotificationManager.IMPORTANCE_DEFAULT))
    val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    val b = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, PAUSED_CHANNEL) else @Suppress("DEPRECATION") Notification.Builder(this)
    mgr.notify(PAUSED_ID, b.setSmallIcon(android.R.drawable.stat_notify_sync)
      .setContentTitle("Paused: open MultiZone to carry on")
      .setContentIntent(open)
      .setAutoCancel(true)
      .build())
    end()
  }

  private fun build(n: Int): Notification {
    val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    if (Build.VERSION.SDK_INT >= 26) {
      mgr.createNotificationChannel(NotificationChannel(CHANNEL, "Chats working", NotificationManager.IMPORTANCE_LOW))
    }
    val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    // "Stop" brings the app forward and has the page stop every run (MainActivity.onNewIntent): the page owns Stop.
    val stop = PendingIntent.getActivity(this, 1, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP).putExtra(EXTRA_STOP_ALL, true), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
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
    const val EXTRA_STOP_ALL = "stopAll"
    const val ACTION_END = "com.multizone.desktop.END"
    const val EXTRA_COUNT = "count"
    private const val CHANNEL = "work"
    private const val NOTE_ID = 7
    private const val PAUSED_CHANNEL = "paused"
    private const val PAUSED_ID = 8
    /** Set by [KeepAlivePlugin.watch]: tells the backend to stop its runs. */
    var outOfTime: (() -> Unit)? = null
    private const val MAX_MS = 5L * 60 * 60 * 1000
  }
}
