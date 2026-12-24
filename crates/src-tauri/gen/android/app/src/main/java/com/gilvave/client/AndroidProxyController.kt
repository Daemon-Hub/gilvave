package com.gilvave.client

import android.os.Handler
import android.os.Looper
import android.util.Log
import android.webkit.JavascriptInterface
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewFeature
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class AndroidProxyController(private val activity: MainActivity) {
  private val mainHandler = Handler(Looper.getMainLooper())
  private val callbackExecutor = Executors.newSingleThreadExecutor()

  @Volatile
  private var lastErrorMessage: String = ""

  companion object {
    private const val TAG = "GilvaveProxy"
    private const val OVERRIDE_TIMEOUT_MS = 4000L
    private const val BRIDGE_PORT_FILENAME = "proxy_bridge_port"
  }

  val jsBridge = AndroidProxyJsBridge()

  inner class AndroidProxyJsBridge {
    @JavascriptInterface
    fun isSupported(): Boolean {
      if (!checkTrustedOnMainThread()) return false
      return this@AndroidProxyController.isSupported()
    }

    @JavascriptInterface
    fun getLastError(): String {
      if (!checkTrustedOnMainThread()) return ""
      return lastErrorMessage
    }

    @JavascriptInterface
    fun applyProxy(port: Int): Boolean {
      if (port !in 1024..65535) {
        lastErrorMessage = "Invalid local bridge port: $port"
        return false
      }
      return applyProxyInternal(port, checkOrigin = true)
    }

    @JavascriptInterface
    fun applyDirect(): Boolean {
      return applyDirectInternal(checkOrigin = true)
    }

    @JavascriptInterface
    fun clearProxy(): Boolean {
      return clearProxyInternal(checkOrigin = true)
    }
  }

  fun isSupported(): Boolean {
    return WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE)
  }

  fun applySavedBridgeIfPresent() {
    if (!isSupported()) {
      return
    }
    val portFile = File(activity.filesDir, BRIDGE_PORT_FILENAME)
    if (!portFile.exists()) {
      return
    }
    val port = try {
      portFile.readText().trim().toIntOrNull()
    } catch (e: Exception) {
      lastErrorMessage = "${e.javaClass.simpleName}: ${e.message ?: "failed reading bridge port"}"
      Log.w(TAG, "Failed reading saved proxy bridge port", e)
      null
    } ?: return
    if (port !in 1024..65535) {
      return
    }
    mainHandler.post {
      try {
        val config = ProxyConfig.Builder()
          .addProxyRule("http://127.0.0.1:$port")
          .build()
        ProxyController.getInstance().setProxyOverride(config, callbackExecutor, Runnable {})
      } catch (e: Exception) {
        lastErrorMessage = "${e.javaClass.simpleName}: ${e.message ?: "failed applying startup proxy"}"
        Log.w(TAG, "Failed applying saved WebView proxy on port $port", e)
      }
    }
  }

  fun release() {
    clearProxyInternal(checkOrigin = false)
    callbackExecutor.shutdownNow()
  }

  private fun applyProxyInternal(port: Int, checkOrigin: Boolean): Boolean {
    lastErrorMessage = ""
    if (!isSupported()) {
      lastErrorMessage = "PROXY_OVERRIDE is not supported by this WebView"
      return false
    }
    return try {
      // Do not call removeImplicitRules() so local LoopbackMediaWsServer continues to bypass proxy.
      val config = ProxyConfig.Builder()
        .addProxyRule("http://127.0.0.1:$port")
        .build()
      applyConfigSync(config, checkOrigin)
    } catch (e: Exception) {
      lastErrorMessage = "${e.javaClass.simpleName}: ${e.message ?: "failed building proxy rule"}"
      Log.w(TAG, "Failed to apply WebView proxy override on port $port", e)
      false
    }
  }

  private fun applyDirectInternal(checkOrigin: Boolean): Boolean {
    lastErrorMessage = ""
    if (!isSupported()) {
      lastErrorMessage = "PROXY_OVERRIDE is not supported by this WebView"
      return false
    }
    return try {
      val config = ProxyConfig.Builder()
        .addDirect()
        .build()
      applyConfigSync(config, checkOrigin)
    } catch (e: Exception) {
      lastErrorMessage = "${e.javaClass.simpleName}: ${e.message ?: "failed applying direct proxy"}"
      Log.w(TAG, "Failed to apply direct proxy override; falling back to clear", e)
      clearProxyInternal(checkOrigin = false)
    }
  }

  private fun clearProxyInternal(checkOrigin: Boolean): Boolean {
    lastErrorMessage = ""
    if (!isSupported()) {
      lastErrorMessage = "PROXY_OVERRIDE is not supported by this WebView"
      return false
    }
    return runOnUiSync("clearProxyOverride", checkOrigin) { onDone ->
      ProxyController.getInstance().clearProxyOverride(callbackExecutor, onDone)
    }
  }

  private fun applyConfigSync(config: ProxyConfig, checkOrigin: Boolean): Boolean {
    return runOnUiSync("setProxyOverride", checkOrigin) { onDone ->
      ProxyController.getInstance().setProxyOverride(config, callbackExecutor, onDone)
    }
  }

  private inline fun runOnUiSync(
    opName: String,
    checkOrigin: Boolean,
    crossinline invoke: (Runnable) -> Unit
  ): Boolean {
    return try {
      if (Looper.myLooper() == Looper.getMainLooper()) {
        if (checkOrigin && !activity.isTrustedWebViewPage()) {
          val url = activity.getActivityWebView()?.url ?: "null"
          lastErrorMessage = "Untrusted WebView origin: $url"
          return false
        }
        invoke(Runnable {})
        return true
      }
      val ok = AtomicBoolean(false)
      val latch = CountDownLatch(1)
      mainHandler.post {
        try {
          if (checkOrigin && !activity.isTrustedWebViewPage()) {
            val url = activity.getActivityWebView()?.url ?: "null"
            lastErrorMessage = "Untrusted WebView origin: $url"
            latch.countDown()
            return@post
          }
          invoke(Runnable {
            ok.set(true)
            latch.countDown()
          })
        } catch (e: Exception) {
          lastErrorMessage = "${e.javaClass.simpleName}: ${e.message ?: "error in $opName"}"
          Log.w(TAG, "Failed inside $opName on main thread", e)
          latch.countDown()
        }
      }
      if (!latch.await(OVERRIDE_TIMEOUT_MS, TimeUnit.MILLISECONDS)) {
        lastErrorMessage = "$opName timed out after ${OVERRIDE_TIMEOUT_MS}ms"
        Log.w(TAG, "Timed out waiting for $opName completion")
        return false
      }
      ok.get()
    } catch (e: Exception) {
      lastErrorMessage = "${e.javaClass.simpleName}: ${e.message ?: "error running $opName"}"
      Log.w(TAG, "Failed to run $opName", e)
      false
    }
  }

  private fun checkTrustedOnMainThread(): Boolean {
    if (Looper.myLooper() == Looper.getMainLooper()) {
      val trusted = activity.isTrustedWebViewPage()
      if (!trusted) {
        val url = activity.getActivityWebView()?.url ?: "null"
        lastErrorMessage = "Untrusted WebView origin: $url"
      }
      return trusted
    }
    var trusted = false
    val latch = CountDownLatch(1)
    mainHandler.post {
      try {
        trusted = activity.isTrustedWebViewPage()
        if (!trusted) {
          val url = activity.getActivityWebView()?.url ?: "null"
          lastErrorMessage = "Untrusted WebView origin: $url"
        }
      } finally {
        latch.countDown()
      }
    }
    return try {
      if (!latch.await(1000, TimeUnit.MILLISECONDS)) {
        lastErrorMessage = "Timed out checking WebView origin"
        false
      } else {
        trusted
      }
    } catch (_: InterruptedException) {
      false
    }
  }
}
