package com.multizone.desktop

import android.content.Intent
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.updatePadding

class MainActivity : TauriActivity() {
  private var web: WebView? = null

  companion object {
    @Volatile var pending: Intent? = null
  }

  override fun onWebViewCreate(webView: WebView) {
    web = webView
  }

  // A share, a multizone:// link, a launcher shortcut or the notification's Stop is kept for the page to take (ShareIntakePlugin); a running page
  // is told to look. Stop too: an activity Android made anew for it has no page yet, and that page knows of no runs.
  private fun stash(i: Intent?) {
    if (i != null && (i.action == Intent.ACTION_SEND || i.action == Intent.ACTION_SEND_MULTIPLE ||
        (i.action == Intent.ACTION_VIEW && i.data?.scheme == "multizone") ||
        i.action == ShareIntakePlugin.ACTION_NEW_CHAT || i.action == ShareIntakePlugin.ACTION_NEW_BOARD ||
        i.getBooleanExtra(KeepAliveService.EXTRA_STOP_ALL, false))) pending = i
  }

  // The notification's Stop: the page owns the runs, so it is asked to stop them all.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    stash(intent)
    web?.evaluateJavascript("window.__mzShareIntake && window.__mzShareIntake(); window.__mzPairIntake && window.__mzPairIntake()", null)
    if (intent.getBooleanExtra(KeepAliveService.EXTRA_STOP_ALL, false)) {
      web?.evaluateJavascript("window.__mzStopAll && window.__mzStopAll()", null)
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Not when the system recreates the activity or reopens it from recents: that intent was taken already.
    if (savedInstanceState == null && (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0) stash(intent)
    // Edge to edge (enforced from target SDK 35), `adjustResize` no longer
    // shrinks the window for the keyboard, so it slid over the composer
    // (0.21). The keyboard's height comes off the bottom of the content
    // instead; the WebView resizes and the page lays out above it. The system
    // bars are left to the page's safe-area padding, as before.
    ViewCompat.setOnApplyWindowInsetsListener(findViewById(android.R.id.content)) { view, insets ->
      view.updatePadding(bottom = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom)
      insets
    }
  }
}
