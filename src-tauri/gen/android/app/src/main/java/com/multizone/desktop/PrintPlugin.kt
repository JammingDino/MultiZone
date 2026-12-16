package com.multizone.desktop

import android.app.Activity
import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintManager
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg
class PrintArgs {
  lateinit var path: String
  var title: String = ""
}

/**
 * Prints a page from a WebView of its own, with no scripts (preview.rs `print_html`): Android's WebView ignores a page's
 * print(). The phone's print screen offers "Save as PDF". Answers once that screen has been asked for.
 */
@TauriPlugin
class PrintPlugin(private val activity: Activity) : Plugin(activity) {
  // Held until the print screen is done with it, or it could be collected with the page half printed.
  private var web: WebView? = null

  @Command
  fun print(invoke: Invoke) {
    val args = invoke.parseArgs(PrintArgs::class.java)
    activity.runOnUiThread {
      try {
        val pm = activity.getSystemService(Context.PRINT_SERVICE) as? PrintManager
          ?: throw Exception("this phone has no printing, so it cannot make a PDF")
        // Open, then gone from the disk: the page is read once. Streamed, as a WebView cuts a long page handed over as text.
        val file = File(args.path)
        val page = file.inputStream()
        file.delete()
        val w = WebView(activity)
        web = w
        w.settings.javaScriptEnabled = false
        w.settings.allowFileAccess = false
        w.settings.allowContentAccess = false
        w.webViewClient = object : WebViewClient() {
          private var asked = false

          override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
            if (request.url.toString() == PAGE) WebResourceResponse("text/html", "utf-8", page) else null

          override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

          override fun onPageFinished(view: WebView, url: String) {
            if (asked) return
            asked = true
            // Fonts carried in the page are still being read as it finishes; maths drawn without them is blank.
            Handler(Looper.getMainLooper()).postDelayed({
              try {
                val title = args.title.ifBlank { "MultiZone" }
                pm.print(title, pages(view, title), PrintAttributes.Builder().build())
                invoke.resolve()
              } catch (e: Exception) {
                invoke.reject(e.message ?: "the print screen would not open")
              }
            }, 300)
          }
        }
        w.loadUrl(PAGE)
      } catch (e: Exception) {
        invoke.reject(e.message ?: "the page could not be printed")
      }
    }
  }

  /** The WebView's own pages, letting go of it when the print screen closes. */
  private fun pages(view: WebView, title: String): PrintDocumentAdapter {
    val own = view.createPrintDocumentAdapter(title)
    return object : PrintDocumentAdapter() {
      override fun onStart() = own.onStart()
      override fun onLayout(old: PrintAttributes?, new: PrintAttributes?, cancel: CancellationSignal?, done: LayoutResultCallback?, extras: Bundle?) =
        own.onLayout(old, new, cancel, done, extras)
      override fun onWrite(ranges: Array<out PageRange>?, to: ParcelFileDescriptor?, cancel: CancellationSignal?, done: WriteResultCallback?) =
        own.onWrite(ranges, to, cancel, done)
      override fun onFinish() {
        own.onFinish()
        if (web === view) web = null
        view.destroy()
      }
    }
  }

  companion object {
    /** Never on the network (.invalid): answered from the file above. */
    const val PAGE = "https://print.invalid/"
  }
}
