package com.gilvave.client

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.View
import android.webkit.PermissionRequest
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override val handleBackNavigation: Boolean = false
  private var mWebView: WebView? = null
  private lateinit var backCallback: OnBackPressedCallback
  private var pendingWebPermissionRequest: PermissionRequest? = null
  private var pendingNativeCameraCallback: ((Boolean) -> Unit)? = null
  private var pendingScreenConsentCallback: ((Int, Intent?) -> Unit)? = null
  private lateinit var screenCaptureLauncher: ActivityResultLauncher<Intent>
  private val nativeMediaControllerDelegate = lazy { AndroidNativeMediaController(this) }
  private val nativeMediaController by nativeMediaControllerDelegate
  private val androidProxyControllerDelegate = lazy { AndroidProxyController(this) }
  private val androidProxyController by androidProxyControllerDelegate

  companion object {
    private const val REQ_CODE_MEDIA_PERMISSIONS = 101
    private const val REQ_CODE_NATIVE_CAMERA = 102
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)

    screenCaptureLauncher = registerForActivityResult(
      ActivityResultContracts.StartActivityForResult()
    ) { result ->
      val cb = pendingScreenConsentCallback
      pendingScreenConsentCallback = null
      cb?.invoke(result.resultCode, result.data)
    }

    window.statusBarColor = Color.parseColor("#0a0e1a")
    window.navigationBarColor = Color.parseColor("#0a0e1a")

    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val topInset = insets.getInsets(
        WindowInsetsCompat.Type.statusBars() or WindowInsetsCompat.Type.displayCutout()
      ).top
      val bottomInset = insets.getInsets(WindowInsetsCompat.Type.navigationBars()).bottom
      view.setPadding(0, topInset, 0, bottomInset)
      insets
    }

    backCallback = object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val wv = mWebView
        if (wv != null) {
          wv.evaluateJavascript("(function() { return (window.__onAndroidBackPressed ? window.__onAndroidBackPressed() : false); })();") { result ->
            val consumed = result == "true" || result == "\"true\""
            if (!consumed) {
              isEnabled = false
              onBackPressedDispatcher.onBackPressed()
              isEnabled = true
            }
          }
        } else {
          isEnabled = false
          onBackPressedDispatcher.onBackPressed()
          isEnabled = true
        }
      }
    }
    onBackPressedDispatcher.addCallback(this, backCallback)
  }

  fun isTrustedWebViewPage(): Boolean {
    val rawUrl = mWebView?.url ?: return false
    return try {
      isTrustedOrigin(Uri.parse(rawUrl))
    } catch (_: Exception) {
      false
    }
  }

  fun getActivityWebView(): WebView? = mWebView

  fun ensureCameraPermission(callback: (Boolean) -> Unit) {
    if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
      callback(true)
      return
    }
    pendingNativeCameraCallback?.invoke(false)
    pendingNativeCameraCallback = callback
    ActivityCompat.requestPermissions(
      this,
      arrayOf(Manifest.permission.CAMERA),
      REQ_CODE_NATIVE_CAMERA
    )
  }

  fun requestScreenCaptureConsent(intent: Intent, callback: (Int, Intent?) -> Unit) {
    pendingScreenConsentCallback?.invoke(RESULT_CANCELED, null)
    pendingScreenConsentCallback = callback
    screenCaptureLauncher.launch(intent)
  }

  private fun isTrustedOrigin(origin: Uri?): Boolean {
    if (origin == null) return false
    val scheme = origin.scheme?.lowercase() ?: return false
    val host = origin.host?.lowercase() ?: ""
    return scheme == "tauri" ||
      ((scheme == "https" || scheme == "http") && host == "tauri.localhost") ||
      (scheme == "https" && (host == "127.0.0.1" || host == "localhost")) ||
      (BuildConfig.DEBUG && scheme == "http" && (host == "127.0.0.1" || host == "localhost"))
  }

  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode == REQ_CODE_NATIVE_CAMERA) {
      val cb = pendingNativeCameraCallback ?: return
      pendingNativeCameraCallback = null
      val granted = ContextCompat.checkSelfPermission(
        this,
        Manifest.permission.CAMERA
      ) == PackageManager.PERMISSION_GRANTED
      cb(granted)
      return
    }
    if (requestCode != REQ_CODE_MEDIA_PERMISSIONS) return

    val pending = pendingWebPermissionRequest ?: return
    pendingWebPermissionRequest = null

    val grantedResources = mutableListOf<String>()
    for (resource in pending.resources) {
      when (resource) {
        PermissionRequest.RESOURCE_AUDIO_CAPTURE -> {
          if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            grantedResources.add(resource)
          }
        }
        PermissionRequest.RESOURCE_VIDEO_CAPTURE -> {
          if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            grantedResources.add(resource)
          }
        }
      }
    }

    if (grantedResources.isNotEmpty()) {
      pending.grant(grantedResources.toTypedArray())
    } else {
      pending.deny()
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    mWebView = webView
    webView.addJavascriptInterface(androidProxyController.jsBridge, "__GILVAVE_ANDROID_PROXY__")
    webView.addJavascriptInterface(nativeMediaController.jsBridge, "__GILVAVE_ANDROID_MEDIA__")
    androidProxyController.applySavedBridgeIfPresent()

    if (BuildConfig.DEBUG) {
      WebView.setWebContentsDebuggingEnabled(true)
      webView.settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
    } else {
      WebView.setWebContentsDebuggingEnabled(false)
      webView.settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
    }

    // Wrap the existing Wry WebChromeClient instead of replacing it so file pickers and fullscreen keep working.
    val baseClient = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      webView.webChromeClient
    } else {
      null
    }

    webView.webChromeClient = object : WebChromeClient() {
      override fun onPermissionRequest(request: PermissionRequest) {
        if (!isTrustedOrigin(request.origin)) {
          request.deny()
          return
        }

        val missingAndroidPermissions = mutableListOf<String>()
        val allowedResources = mutableListOf<String>()
        for (resource in request.resources) {
          when (resource) {
            PermissionRequest.RESOURCE_AUDIO_CAPTURE -> {
              allowedResources.add(resource)
              if (ContextCompat.checkSelfPermission(this@MainActivity, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                missingAndroidPermissions.add(Manifest.permission.RECORD_AUDIO)
              }
            }
            PermissionRequest.RESOURCE_VIDEO_CAPTURE -> {
              allowedResources.add(resource)
              if (ContextCompat.checkSelfPermission(this@MainActivity, Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
                missingAndroidPermissions.add(Manifest.permission.CAMERA)
              }
            }
          }
        }

        if (allowedResources.isEmpty()) {
          request.deny()
          return
        }

        if (missingAndroidPermissions.isEmpty()) {
          request.grant(allowedResources.toTypedArray())
        } else {
          pendingWebPermissionRequest?.deny()
          pendingWebPermissionRequest = request
          ActivityCompat.requestPermissions(
            this@MainActivity,
            missingAndroidPermissions.toTypedArray(),
            REQ_CODE_MEDIA_PERMISSIONS
          )
        }
      }

      override fun onShowFileChooser(
        webView: WebView?,
        filePathCallback: ValueCallback<Array<Uri>>?,
        fileChooserParams: FileChooserParams?
      ): Boolean {
        return baseClient?.onShowFileChooser(webView, filePathCallback, fileChooserParams)
          ?: super.onShowFileChooser(webView, filePathCallback, fileChooserParams)
      }

      override fun onShowCustomView(view: View?, callback: CustomViewCallback?) {
        if (baseClient != null) {
          baseClient.onShowCustomView(view, callback)
        } else {
          super.onShowCustomView(view, callback)
        }
      }

      override fun onHideCustomView() {
        if (baseClient != null) {
          baseClient.onHideCustomView()
        } else {
          super.onHideCustomView()
        }
      }
    }

    try {
      val packageInfo = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        packageManager.getPackageInfo(packageName, PackageManager.PackageInfoFlags.of(0))
      } else {
        @Suppress("DEPRECATION")
        packageManager.getPackageInfo(packageName, 0)
      }
      val prefs = getSharedPreferences("gilvave_webview_meta", MODE_PRIVATE)
      val lastUpdateTime = prefs.getLong("last_update_time", 0L)
      if (lastUpdateTime != packageInfo.lastUpdateTime) {
        webView.clearCache(true)
        prefs.edit().putLong("last_update_time", packageInfo.lastUpdateTime).apply()
      }
    } catch (_: Exception) {}
  }

  override fun onDestroy() {
    if (androidProxyControllerDelegate.isInitialized()) {
      androidProxyController.release()
    }
    if (nativeMediaControllerDelegate.isInitialized()) {
      nativeMediaController.releaseAll()
    }
    super.onDestroy()
  }
}
