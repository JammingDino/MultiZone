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

  override fun onWebViewCreate(webView: WebView) {
    web = webView
  }

  // The notification's Stop: the page owns the runs, so it is asked to stop them all.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    if (intent.getBooleanExtra(KeepAliveService.EXTRA_STOP_ALL, false)) {
      web?.evaluateJavascript("window.__mzStopAll && window.__mzStopAll()", null)
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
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
