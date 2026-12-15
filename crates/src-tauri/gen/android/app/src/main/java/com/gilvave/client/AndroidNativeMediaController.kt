package com.gilvave.client

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.Process
import android.util.DisplayMetrics
import android.util.Range
import android.util.Size
import android.view.Surface
import android.webkit.JavascriptInterface
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Native Android media engine handling:
 * 1) Real Camera2 capability probing + multi-camera live switching -> hardware MediaCodec H.264
 * 2) MediaProjection screen capture + Android 10+ AudioPlaybackCapture (excluding own UID)
 * 3) Authenticated 127.0.0.1 binary WebSocket streaming to WebCodecs (`native_stream_bridge.rs`)
 */
class AndroidNativeMediaController(private val activity: MainActivity) {
  private val mainHandler = Handler(Looper.getMainLooper())
  private val cameraManager = activity.getSystemService(Context.CAMERA_SERVICE) as CameraManager
  private val projectionManager =
    activity.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager

  private val cameraLock = Any()
  private var cameraThread: HandlerThread? = null
  private var cameraHandler: Handler? = null
  private var cameraWs: LoopbackMediaWsServer? = null
  private var cameraDevice: CameraDevice? = null
  private var cameraSession: CameraCaptureSession? = null
  private var cameraCodec: MediaCodec? = null
  private var cameraInputSurface: Surface? = null
  private var cameraDrainThread: Thread? = null
  private val cameraStreaming = AtomicBoolean(false)
  private var activeCameraId: String? = null
  private var activeCameraWidth: Int = 1280
  private var activeCameraHeight: Int = 720
  private var activeCameraFps: Int = 30
  private var activeCameraBitrate: Int = 1_800_000
  private var cameraSessionToken: Long = 0L

  private val screenLock = Any()
  private var screenWs: LoopbackMediaWsServer? = null
  private var mediaProjection: MediaProjection? = null
  private var projectionCallback: MediaProjection.Callback? = null
  private var virtualDisplay: VirtualDisplay? = null
  private var screenCodec: MediaCodec? = null
  private var screenInputSurface: Surface? = null
  private var screenDrainThread: Thread? = null
  private var audioRecord: AudioRecord? = null
  private var audioThread: Thread? = null
  private val screenStreaming = AtomicBoolean(false)
  private val screenAudioEnabled = AtomicBoolean(false)
  private var screenWidth: Int = 1280
  private var screenHeight: Int = 720
  private var screenFps: Int = 30
  private var screenBitrate: Int = 4_500_000
  private var screenHasAudio: Boolean = false
  private var screenSessionToken: Long = 0L

  val jsBridge = AndroidMediaJsBridge()

  inner class AndroidMediaJsBridge {
    @JavascriptInterface
    fun isAvailable(): Boolean = true

    @JavascriptInterface
    fun listCameras(): String {
      if (!isTrustedCallerSync()) return "[]"
      return listCamerasJson()
    }

    @JavascriptInterface
    fun startVoiceService(withCamera: Boolean) {
      if (!isTrustedCallerSync()) return
      mainHandler.post {
        if (!activity.isTrustedWebViewPage()) return@post
        VoiceMediaService.startForVoice(
          context = activity,
          withCamera = withCamera,
          withProjection = screenStreaming.get()
        )
      }
    }

    @JavascriptInterface
    fun stopVoiceService() {
      if (!isTrustedCallerSync()) return
      mainHandler.post {
        stopCameraInternal(sendEnded = false)
        stopScreenShareInternal(sendEnded = false)
        VoiceMediaService.stopVoice(activity)
      }
    }

    @JavascriptInterface
    fun startCamera(
      reqId: String,
      cameraId: String,
      width: Int,
      height: Int,
      fps: Int,
      bitrateBps: Int
    ) {
      runGuardedAsync(reqId) {
        startOrSwitchCameraAsync(
          reqId = reqId,
          requestedCameraId = cameraId.ifBlank { null },
          width = width,
          height = height,
          fps = fps,
          bitrateBps = bitrateBps,
          reuseWs = false
        )
      }
    }

    @JavascriptInterface
    fun switchCamera(
      reqId: String,
      cameraId: String,
      width: Int,
      height: Int,
      fps: Int,
      bitrateBps: Int
    ) {
      runGuardedAsync(reqId) {
        startOrSwitchCameraAsync(
          reqId = reqId,
          requestedCameraId = cameraId.ifBlank { null },
          width = width,
          height = height,
          fps = fps,
          bitrateBps = bitrateBps,
          reuseWs = true
        )
      }
    }

    @JavascriptInterface
    fun updateCameraQuality(reqId: String, width: Int, height: Int, fps: Int, bitrateBps: Int) {
      runGuardedAsync(reqId) {
        val currentId = synchronized(cameraLock) { activeCameraId }
        if (currentId == null) {
          resolveJs(reqId, "{}", null)
          return@runGuardedAsync
        }
        startOrSwitchCameraAsync(
          reqId = reqId,
          requestedCameraId = currentId,
          width = width,
          height = height,
          fps = fps,
          bitrateBps = bitrateBps,
          reuseWs = true
        )
      }
    }

    @JavascriptInterface
    fun stopCamera(reqId: String) {
      runGuardedAsync(reqId) {
        stopCameraInternal(sendEnded = true)
        VoiceMediaService.startForVoice(
          context = activity,
          withCamera = false,
          withProjection = screenStreaming.get()
        )
        resolveJs(reqId, "{}", null)
      }
    }

    @JavascriptInterface
    fun startScreenShare(
      reqId: String,
      width: Int,
      height: Int,
      fps: Int,
      bitrateBps: Int,
      includeAudio: Boolean
    ) {
      runGuardedAsync(reqId) {
        startScreenShareAsync(reqId, width, height, fps, bitrateBps, includeAudio)
      }
    }

    @JavascriptInterface
    fun updateScreenQuality(reqId: String, width: Int, height: Int, fps: Int, bitrateBps: Int) {
      runGuardedAsync(reqId) {
        val ok = updateScreenQualityInternal(width, height, fps, bitrateBps)
        if (ok) {
          resolveJs(reqId, "{}", null)
        } else {
          resolveJs(reqId, null, "No active Android screen share to reconfigure")
        }
      }
    }

    @JavascriptInterface
    fun setScreenAudio(enabled: Boolean) {
      if (!isTrustedCallerSync()) return
      screenAudioEnabled.set(enabled)
    }

    @JavascriptInterface
    fun stopScreenShare(reqId: String) {
      runGuardedAsync(reqId) {
        stopScreenShareInternal(sendEnded = true)
        VoiceMediaService.startForVoice(
          context = activity,
          withCamera = synchronized(cameraLock) { activeCameraId != null },
          withProjection = false
        )
        resolveJs(reqId, "{}", null)
      }
    }
  }

  private fun isTrustedCallerSync(): Boolean {
    if (Looper.myLooper() == Looper.getMainLooper()) {
      return activity.isTrustedWebViewPage()
    }
    var trusted = false
    val latch = java.util.concurrent.CountDownLatch(1)
    mainHandler.post {
      trusted = activity.isTrustedWebViewPage()
      latch.countDown()
    }
    try {
      latch.await()
    } catch (_: InterruptedException) {}
    return trusted
  }

  private fun runGuardedAsync(reqId: String, block: () -> Unit) {
    mainHandler.post {
      if (!activity.isTrustedWebViewPage()) {
        resolveJs(reqId, null, "Untrusted origin")
        return@post
      }
      try {
        block()
      } catch (t: Throwable) {
        resolveJs(reqId, null, t.message ?: "Native media operation failed")
      }
    }
  }

  private fun resolveJs(reqId: String, resultJson: String?, errorMsg: String?) {
    mainHandler.post {
      val wv = activity.getActivityWebView() ?: return@post
      val reqQuoted = JSONObject.quote(reqId)
      val resArg = if (resultJson != null) JSONObject.quote(resultJson) else "null"
      val errArg = if (errorMsg != null) JSONObject.quote(errorMsg) else "null"
      wv.evaluateJavascript(
        "window.__gilvaveAndroidResolve && window.__gilvaveAndroidResolve($reqQuoted, $resArg, $errArg);",
        null
      )
    }
  }

  fun listCamerasJson(): String {
    data class RawCamera(
      val id: String,
      val facing: String,
      val facingOrder: Int,
      val focalLength: Float,
      val maxWidth: Int?,
      val maxHeight: Int?,
      val maxFps: Int?
    )

    val rawList = mutableListOf<RawCamera>()
    val ids = try {
      cameraManager.cameraIdList
    } catch (_: Exception) {
      emptyArray()
    }

    for (id in ids) {
      try {
        val chars = cameraManager.getCameraCharacteristics(id)
        val lensFacing = chars.get(CameraCharacteristics.LENS_FACING)
        val (facing, order) = when (lensFacing) {
          CameraCharacteristics.LENS_FACING_FRONT -> "FRONT" to 0
          CameraCharacteristics.LENS_FACING_BACK -> "BACK" to 1
          CameraCharacteristics.LENS_FACING_EXTERNAL -> "EXTERNAL" to 2
          else -> "UNKNOWN" to 3
        }

        val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        val sizes = map?.getOutputSizes(MediaCodec::class.java)
          ?: map?.getOutputSizes(SurfaceTexture::class.java)
          ?: emptyArray()
        val maxSize = sizes.maxByOrNull { it.width.toLong() * it.height.toLong() }

        val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
        val maxFps = fpsRanges?.maxOfOrNull { it.upper }

        val focals = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)
        val focal = focals?.firstOrNull() ?: 4.0f

        rawList.add(
          RawCamera(
            id = id,
            facing = facing,
            facingOrder = order,
            focalLength = focal,
            maxWidth = maxSize?.width,
            maxHeight = maxSize?.height,
            maxFps = maxFps
          )
        )
      } catch (_: Exception) {}
    }

    val sorted = rawList.sortedWith(compareBy({ it.facingOrder }, { it.id }))
    val countByFacing = sorted.groupingBy { it.facing }.eachCount()
    val indexByFacing = mutableMapOf<String, Int>()

    val arr = JSONArray()
    for (cam in sorted) {
      val idx = (indexByFacing[cam.facing] ?: 0) + 1
      indexByFacing[cam.facing] = idx
      val totalForFacing = countByFacing[cam.facing] ?: 1

      val baseLabel = when (cam.facing) {
        "FRONT" -> "Фронтальная"
        "BACK" -> "Основная"
        "EXTERNAL" -> "Внешняя"
        else -> "Камера"
      }
      val label = if (totalForFacing > 1) {
        val resTag = if (cam.maxWidth != null && cam.maxHeight != null) {
          val mp = ((cam.maxWidth.toLong() * cam.maxHeight.toLong()) / 1_000_000L).toInt()
          if (mp >= 1) " • ${cam.maxHeight}p" else ""
        } else {
          ""
        }
        when {
          cam.facing == "BACK" && idx == 1 -> "$baseLabel$resTag"
          cam.facing == "BACK" && cam.focalLength < 2.8f -> "$baseLabel (широкая)$resTag"
          cam.facing == "BACK" && cam.focalLength > 6.0f -> "$baseLabel (теле)$resTag"
          else -> "$baseLabel $idx$resTag"
        }
      } else {
        baseLabel
      }

      val obj = JSONObject()
      obj.put("id", cam.id)
      obj.put("label", label)
      obj.put("facing", cam.facing)
      if (cam.maxWidth != null) obj.put("max_width", cam.maxWidth)
      if (cam.maxHeight != null) obj.put("max_height", cam.maxHeight)
      if (cam.maxFps != null) obj.put("max_fps", cam.maxFps)
      arr.put(obj)
    }
    return arr.toString()
  }

  private fun startOrSwitchCameraAsync(
    reqId: String,
    requestedCameraId: String?,
    width: Int,
    height: Int,
    fps: Int,
    bitrateBps: Int,
    reuseWs: Boolean
  ) {
    activity.ensureCameraPermission { granted ->
      if (!granted) {
        resolveJs(reqId, null, "Camera permission denied")
        return@ensureCameraPermission
      }

      val targetId = resolveTargetCameraId(requestedCameraId)
      if (targetId == null) {
        resolveJs(reqId, null, "No Android camera available")
        return@ensureCameraPermission
      }

      VoiceMediaService.startForVoice(
        context = activity,
        withCamera = true,
        withProjection = screenStreaming.get()
      )

      try {
        val streamInfo = openCameraPipeline(
          cameraId = targetId,
          reqWidth = width,
          reqHeight = height,
          reqFps = fps,
          bitrateBps = bitrateBps,
          reuseWs = reuseWs
        )
        resolveJs(reqId, streamInfo.toString(), null)
      } catch (t: Throwable) {
        stopCameraInternal(sendEnded = true)
        resolveJs(reqId, null, t.message ?: "Failed to start Camera2")
      }
    }
  }

  private fun resolveTargetCameraId(requestedId: String?): String? {
    val ids = try {
      cameraManager.cameraIdList
    } catch (_: Exception) {
      emptyArray()
    }
    if (ids.isEmpty()) return null
    if (requestedId != null && ids.contains(requestedId)) {
      return requestedId
    }
    // Prefer Front camera by default for voice/video calls, falling back to first camera.
    for (id in ids) {
      val facing = try {
        cameraManager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING)
      } catch (_: Exception) {
        null
      }
      if (facing == CameraCharacteristics.LENS_FACING_FRONT) {
        return id
      }
    }
    return ids.first()
  }

  @SuppressLint("MissingPermission")
  private fun openCameraPipeline(
    cameraId: String,
    reqWidth: Int,
    reqHeight: Int,
    reqFps: Int,
    bitrateBps: Int,
    reuseWs: Boolean
  ): JSONObject {
    ensureCameraThread()

    val chars = cameraManager.getCameraCharacteristics(cameraId)
    val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
    val outputSizes = map?.getOutputSizes(MediaCodec::class.java)
      ?: map?.getOutputSizes(SurfaceTexture::class.java)
      ?: arrayOf(Size(1280, 720))

    val chosenSize = chooseBestCameraSize(outputSizes, reqWidth, reqHeight)
    val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
    val chosenFpsRange = chooseBestFpsRange(fpsRanges, reqFps)
    val effectiveFps = chosenFpsRange?.upper ?: reqFps.coerceIn(15, 60)

    val (encW, encH, codec) = createH264SurfaceEncoder(
      targetWidth = chosenSize.width,
      targetHeight = chosenSize.height,
      fps = effectiveFps,
      bitrateBps = bitrateBps
    )
    val surface = codec.createInputSurface()
    codec.start()

    val ws: LoopbackMediaWsServer
    val token: Long
    synchronized(cameraLock) {
      token = ++cameraSessionToken
      // Close existing device/session/codec before opening the next lens, keeping WS alive if switching.
      teardownCameraDeviceLocked()
      val existingWs = if (reuseWs) cameraWs else null
      if (existingWs != null) {
        ws = existingWs
      } else {
        cameraWs?.close()
        ws = LoopbackMediaWsServer()
        cameraWs = ws
      }
      cameraCodec = codec
      cameraInputSurface = surface
      activeCameraId = cameraId
      activeCameraWidth = encW
      activeCameraHeight = encH
      activeCameraFps = effectiveFps
      activeCameraBitrate = bitrateBps
      cameraStreaming.set(true)
    }

    val drainThread = startEncoderDrainThread(
      name = "GilvaveCamH264Drain",
      codec = codec,
      ws = ws,
      width = encW,
      height = encH,
      aliveCheck = { cameraStreaming.get() && synchronized(cameraLock) { cameraSessionToken == token } }
    )
    synchronized(cameraLock) {
      cameraDrainThread = drainThread
    }

    val handler = cameraHandler ?: Handler(Looper.getMainLooper())
    cameraManager.openCamera(
      cameraId,
      object : CameraDevice.StateCallback() {
        override fun onOpened(device: CameraDevice) {
          val currentMatches = synchronized(cameraLock) {
            if (cameraSessionToken != token || !cameraStreaming.get()) {
              false
            } else {
              cameraDevice = device
              true
            }
          }
          if (!currentMatches) {
            device.close()
            return
          }
          startCameraCaptureSession(device, surface, chosenFpsRange, token, handler)
        }

        override fun onDisconnected(device: CameraDevice) {
          device.close()
          synchronized(cameraLock) {
            if (cameraDevice === device) {
              cameraDevice = null
            }
          }
        }

        override fun onError(device: CameraDevice, error: Int) {
          device.close()
          synchronized(cameraLock) {
            if (cameraDevice === device) {
              cameraDevice = null
            }
          }
        }
      },
      handler
    )

    return JSONObject().apply {
      put("ws_port", ws.port)
      put("auth_token", ws.authToken)
      put("width", encW)
      put("height", encH)
      put("fps", effectiveFps)
      put("has_audio", false)
    }
  }

  private fun startCameraCaptureSession(
    device: CameraDevice,
    surface: Surface,
    fpsRange: Range<Int>?,
    token: Long,
    handler: Handler
  ) {
    val stateCallback = object : CameraCaptureSession.StateCallback() {
      override fun onConfigured(session: CameraCaptureSession) {
        val active = synchronized(cameraLock) {
          if (cameraSessionToken != token || !cameraStreaming.get()) {
            false
          } else {
            cameraSession = session
            true
          }
        }
        if (!active) {
          session.close()
          return
        }
        try {
          val builder = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
            addTarget(surface)
            set(
              CaptureRequest.CONTROL_MODE,
              CaptureRequest.CONTROL_MODE_AUTO
            )
            set(
              CaptureRequest.CONTROL_AF_MODE,
              CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO
            )
            if (fpsRange != null) {
              set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, fpsRange)
            }
          }
          session.setRepeatingRequest(builder.build(), null, handler)
        } catch (_: Exception) {}
      }

      override fun onConfigureFailed(session: CameraCaptureSession) {
        session.close()
      }
    }

    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        val cfg = SessionConfiguration(
          SessionConfiguration.SESSION_REGULAR,
          listOf(OutputConfiguration(surface)),
          Executors.newSingleThreadExecutor(),
          stateCallback
        )
        device.createCaptureSession(cfg)
      } else {
        @Suppress("DEPRECATION")
        device.createCaptureSession(listOf(surface), stateCallback, handler)
      }
    } catch (_: Exception) {}
  }

  private fun teardownCameraDeviceLocked() {
    cameraStreaming.set(false)
    try {
      cameraSession?.stopRepeating()
    } catch (_: Exception) {}
    try {
      cameraSession?.close()
    } catch (_: Exception) {}
    cameraSession = null

    try {
      cameraDevice?.close()
    } catch (_: Exception) {}
    cameraDevice = null

    try {
      cameraCodec?.signalEndOfInputStream()
    } catch (_: Exception) {}
    try {
      cameraCodec?.stop()
    } catch (_: Exception) {}
    try {
      cameraCodec?.release()
    } catch (_: Exception) {}
    cameraCodec = null

    try {
      cameraInputSurface?.release()
    } catch (_: Exception) {}
    cameraInputSurface = null
    cameraDrainThread = null
  }

  private fun stopCameraInternal(sendEnded: Boolean) {
    val wsToClose: LoopbackMediaWsServer?
    synchronized(cameraLock) {
      ++cameraSessionToken
      teardownCameraDeviceLocked()
      activeCameraId = null
      wsToClose = cameraWs
      cameraWs = null
    }
    if (sendEnded) {
      wsToClose?.sendEnded()
    }
    wsToClose?.close()
  }

  private fun startScreenShareAsync(
    reqId: String,
    reqWidth: Int,
    reqHeight: Int,
    reqFps: Int,
    bitrateBps: Int,
    includeAudio: Boolean
  ) {
    val captureIntent = projectionManager.createScreenCaptureIntent()
    activity.requestScreenCaptureConsent(captureIntent) { resultCode, data ->
      if (resultCode != Activity.RESULT_OK || data == null) {
        resolveJs(reqId, null, "Screen capture permission denied")
        return@requestScreenCaptureConsent
      }

      VoiceMediaService.startForVoice(
        context = activity,
        withCamera = synchronized(cameraLock) { activeCameraId != null },
        withProjection = true
      ) {
        try {
          val info = startProjectionPipeline(
            resultCode = resultCode,
            data = data,
            reqWidth = reqWidth,
            reqHeight = reqHeight,
            reqFps = reqFps,
            bitrateBps = bitrateBps,
            includeAudio = includeAudio
          )
          resolveJs(reqId, info.toString(), null)
        } catch (t: Throwable) {
          stopScreenShareInternal(sendEnded = true)
          resolveJs(reqId, null, t.message ?: "Failed to start Android MediaProjection")
        }
      }
    }
  }

  private fun startProjectionPipeline(
    resultCode: Int,
    data: Intent,
    reqWidth: Int,
    reqHeight: Int,
    reqFps: Int,
    bitrateBps: Int,
    includeAudio: Boolean
  ): JSONObject {
    stopScreenShareInternal(sendEnded = false)

    val projection = projectionManager.getMediaProjection(resultCode, data)
      ?: throw IllegalStateException("MediaProjection returned null")

    val (dispW, dispH, dpi) = currentDisplayMetrics()
    val (targetW, targetH) = fitAspectWithinBounds(dispW, dispH, reqWidth, reqHeight)
    val fps = reqFps.coerceIn(15, 60)

    val (encW, encH, codec) = createH264SurfaceEncoder(
      targetWidth = targetW,
      targetHeight = targetH,
      fps = fps,
      bitrateBps = bitrateBps
    )
    val surface = codec.createInputSurface()
    codec.start()

    val ws = LoopbackMediaWsServer()
    val token = synchronized(screenLock) {
      ++screenSessionToken
    }

    val projCb = object : MediaProjection.Callback() {
      override fun onStop() {
        val isCurrent = synchronized(screenLock) { screenSessionToken == token }
        if (isCurrent) {
          stopScreenShareInternal(sendEnded = true)
          VoiceMediaService.startForVoice(
            context = activity,
            withCamera = synchronized(cameraLock) { activeCameraId != null },
            withProjection = false
          )
        }
      }
    }
    projection.registerCallback(projCb, mainHandler)

    val vDisplay = projection.createVirtualDisplay(
      "GilvaveScreenShare",
      encW,
      encH,
      dpi,
      DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
      surface,
      null,
      mainHandler
    )

    screenAudioEnabled.set(includeAudio)
    val (audioRec, audioReaderThread, hasAudio) = startAudioPlaybackCapture(projection, ws, token)

    synchronized(screenLock) {
      screenWs = ws
      mediaProjection = projection
      projectionCallback = projCb
      virtualDisplay = vDisplay
      screenCodec = codec
      screenInputSurface = surface
      audioRecord = audioRec
      audioThread = audioReaderThread
      screenWidth = encW
      screenHeight = encH
      screenFps = fps
      screenBitrate = bitrateBps
      screenHasAudio = hasAudio
      screenStreaming.set(true)
      screenDrainThread = startEncoderDrainThread(
        name = "GilvaveScreenH264Drain",
        codec = codec,
        ws = ws,
        width = encW,
        height = encH,
        aliveCheck = { screenStreaming.get() && synchronized(screenLock) { screenSessionToken == token } }
      )
    }

    return JSONObject().apply {
      put("ws_port", ws.port)
      put("auth_token", ws.authToken)
      put("width", encW)
      put("height", encH)
      put("fps", fps)
      put("has_audio", hasAudio)
    }
  }

  private fun updateScreenQualityInternal(
    reqWidth: Int,
    reqHeight: Int,
    reqFps: Int,
    bitrateBps: Int
  ): Boolean {
    val (_, vDisplay, ws, token) = synchronized(screenLock) {
      if (!screenStreaming.get() || mediaProjection == null || virtualDisplay == null || screenWs == null) {
        return false
      }
      Tuple4(mediaProjection!!, virtualDisplay!!, screenWs!!, screenSessionToken)
    }

    val (dispW, dispH, dpi) = currentDisplayMetrics()
    val (targetW, targetH) = fitAspectWithinBounds(dispW, dispH, reqWidth, reqHeight)
    val fps = reqFps.coerceIn(15, 60)

    val (encW, encH, newCodec) = createH264SurfaceEncoder(
      targetWidth = targetW,
      targetHeight = targetH,
      fps = fps,
      bitrateBps = bitrateBps
    )
    val newSurface = newCodec.createInputSurface()
    newCodec.start()

    synchronized(screenLock) {
      if (!screenStreaming.get() || screenSessionToken != token) {
        newCodec.stop()
        newCodec.release()
        newSurface.release()
        return false
      }

      vDisplay.resize(encW, encH, dpi)
      vDisplay.setSurface(newSurface)

      val oldCodec = screenCodec
      val oldSurface = screenInputSurface
      screenCodec = newCodec
      screenInputSurface = newSurface
      screenWidth = encW
      screenHeight = encH
      screenFps = fps
      screenBitrate = bitrateBps

      try {
        oldCodec?.signalEndOfInputStream()
      } catch (_: Exception) {}
      try {
        oldCodec?.stop()
      } catch (_: Exception) {}
      try {
        oldCodec?.release()
      } catch (_: Exception) {}
      try {
        oldSurface?.release()
      } catch (_: Exception) {}

      screenDrainThread = startEncoderDrainThread(
        name = "GilvaveScreenH264Drain",
        codec = newCodec,
        ws = ws,
        width = encW,
        height = encH,
        aliveCheck = { screenStreaming.get() && synchronized(screenLock) { screenSessionToken == token } }
      )
    }
    return true
  }

  @SuppressLint("MissingPermission")
  private fun startAudioPlaybackCapture(
    projection: MediaProjection,
    ws: LoopbackMediaWsServer,
    token: Long
  ): Triple<AudioRecord?, Thread?, Boolean> {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
      return Triple(null, null, false)
    }
    val hasMicPerm = ContextCompat.checkSelfPermission(
      activity,
      android.Manifest.permission.RECORD_AUDIO
    ) == PackageManager.PERMISSION_GRANTED
    if (!hasMicPerm) {
      return Triple(null, null, false)
    }

    return try {
      val captureConfig = AudioPlaybackCaptureConfiguration.Builder(projection)
        .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
        .addMatchingUsage(AudioAttributes.USAGE_GAME)
        .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
        .excludeUid(Process.myUid())
        .build()

      val sampleRate = 48_000
      val channels = 2
      val format = AudioFormat.Builder()
        .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
        .setSampleRate(sampleRate)
        .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
        .build()

      val minBuf = AudioRecord.getMinBufferSize(
        sampleRate,
        AudioFormat.CHANNEL_IN_STEREO,
        AudioFormat.ENCODING_PCM_FLOAT
      ).coerceAtLeast(3840 * 4)

      val record = AudioRecord.Builder()
        .setAudioPlaybackCaptureConfig(captureConfig)
        .setAudioFormat(format)
        .setBufferSizeInBytes(minBuf * 2)
        .build()

      if (record.state != AudioRecord.STATE_INITIALIZED) {
        record.release()
        return Triple(null, null, false)
      }

      record.startRecording()
      val reader = Thread({
        val frameSamples = 960 * channels // 20ms at 48kHz stereo
        val floatBuf = FloatArray(frameSamples)
        var totalFrames = 0L
        while (screenStreaming.get() && synchronized(screenLock) { screenSessionToken == token }) {
          val read = try {
            record.read(floatBuf, 0, floatBuf.size, AudioRecord.READ_BLOCKING)
          } catch (_: Throwable) {
            break
          }
          if (read <= 0) {
            continue
          }
          val tsUs = (totalFrames * 1_000_000L) / sampleRate
          totalFrames += (read / channels).toLong()
          if (screenAudioEnabled.get()) {
            ws.sendAudioPcmFloat(channels, sampleRate, tsUs, floatBuf, read)
          }
        }
      }, "GilvavePlaybackAudioCapture")
      reader.isDaemon = true
      reader.start()
      Triple(record, reader, true)
    } catch (_: Throwable) {
      Triple(null, null, false)
    }
  }

  private fun stopScreenShareInternal(sendEnded: Boolean) {
    val wsToClose: LoopbackMediaWsServer?
    val projToStop: MediaProjection?
    val cbToUnregister: MediaProjection.Callback?
    synchronized(screenLock) {
      ++screenSessionToken
      screenStreaming.set(false)
      screenHasAudio = false

      try {
        audioRecord?.stop()
      } catch (_: Exception) {}
      try {
        audioRecord?.release()
      } catch (_: Exception) {}
      audioRecord = null
      audioThread = null

      try {
        virtualDisplay?.release()
      } catch (_: Exception) {}
      virtualDisplay = null

      try {
        screenCodec?.signalEndOfInputStream()
      } catch (_: Exception) {}
      try {
        screenCodec?.stop()
      } catch (_: Exception) {}
      try {
        screenCodec?.release()
      } catch (_: Exception) {}
      screenCodec = null

      try {
        screenInputSurface?.release()
      } catch (_: Exception) {}
      screenInputSurface = null
      screenDrainThread = null

      cbToUnregister = projectionCallback
      projectionCallback = null
      projToStop = mediaProjection
      mediaProjection = null

      wsToClose = screenWs
      screenWs = null
    }

    if (projToStop != null) {
      if (cbToUnregister != null) {
        try {
          projToStop.unregisterCallback(cbToUnregister)
        } catch (_: Exception) {}
      }
      try {
        projToStop.stop()
      } catch (_: Exception) {}
    }

    if (sendEnded) {
      wsToClose?.sendEnded()
    }
    wsToClose?.close()
  }

  fun releaseAll() {
    stopCameraInternal(sendEnded = false)
    stopScreenShareInternal(sendEnded = false)
    VoiceMediaService.stopVoice(activity)
    cameraThread?.quitSafely()
    cameraThread = null
    cameraHandler = null
  }

  private fun ensureCameraThread() {
    if (cameraThread == null) {
      val thread = HandlerThread("GilvaveCamera2Thread")
      thread.start()
      cameraThread = thread
      cameraHandler = Handler(thread.looper)
    }
  }

  private fun createH264SurfaceEncoder(
    targetWidth: Int,
    targetHeight: Int,
    fps: Int,
    bitrateBps: Int
  ): Triple<Int, Int, MediaCodec> {
    val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    val caps = try {
      codec.codecInfo.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC).videoCapabilities
    } catch (_: Exception) {
      null
    }

    val wAlign = caps?.widthAlignment ?: 16
    val hAlign = caps?.heightAlignment ?: 16
    var encW = ((targetWidth / max(1, wAlign)) * max(1, wAlign)).coerceAtLeast(16)
    var encH = ((targetHeight / max(1, hAlign)) * max(1, hAlign)).coerceAtLeast(16)

    if (caps != null && !caps.isSizeSupported(encW, encH)) {
      encW = ((targetWidth and 15.inv())).coerceIn(
        caps.supportedWidths.lower,
        caps.supportedWidths.upper
      )
      encH = ((targetHeight and 15.inv())).coerceIn(
        caps.supportedHeights.lower,
        caps.supportedHeights.upper
      )
    }

    val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, encW, encH).apply {
      setInteger(
        MediaFormat.KEY_COLOR_FORMAT,
        MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface
      )
      setInteger(MediaFormat.KEY_BIT_RATE, bitrateBps.coerceIn(300_000, 18_000_000))
      setInteger(MediaFormat.KEY_FRAME_RATE, fps)
      setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
      setInteger(
        MediaFormat.KEY_BITRATE_MODE,
        MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_VBR
      )
    }

    try {
      codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
    } catch (_: Exception) {
      val fallbackFormat =
        MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, encW, encH).apply {
          setInteger(
            MediaFormat.KEY_COLOR_FORMAT,
            MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface
          )
          setInteger(MediaFormat.KEY_BIT_RATE, bitrateBps.coerceIn(300_000, 12_000_000))
          setInteger(MediaFormat.KEY_FRAME_RATE, fps)
          setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
        }
      codec.configure(fallbackFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
    }

    return Triple(encW, encH, codec)
  }

  private fun startEncoderDrainThread(
    name: String,
    codec: MediaCodec,
    ws: LoopbackMediaWsServer,
    width: Int,
    height: Int,
    aliveCheck: () -> Boolean
  ): Thread {
    val thread = Thread({
      val info = MediaCodec.BufferInfo()
      var cachedConfig: ByteArray? = null
      var forcedFirstKey = false

      while (aliveCheck()) {
        val outIdx = try {
          codec.dequeueOutputBuffer(info, 15_000)
        } catch (_: Throwable) {
          break
        }
        if (outIdx < 0) {
          continue
        }
        try {
          val buf: ByteBuffer? = codec.getOutputBuffer(outIdx)
          if (buf != null && info.size > 0) {
            buf.position(info.offset)
            buf.limit(info.offset + info.size)
            val data = ByteArray(info.size)
            buf.get(data)

            val isConfig = (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0
            if (isConfig) {
              cachedConfig = data
              if (!forcedFirstKey) {
                forcedFirstKey = true
                try {
                  codec.setParameters(
                    Bundle().apply {
                      putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
                    }
                  )
                } catch (_: Exception) {}
              }
            } else {
              val isKey = (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0
              val cfg = cachedConfig
              val payload = if (isKey && cfg != null && !containsSpsNal(data)) {
                val combined = ByteArray(cfg.size + data.size)
                System.arraycopy(cfg, 0, combined, 0, cfg.size)
                System.arraycopy(data, 0, combined, cfg.size, data.size)
                combined
              } else {
                data
              }
              ws.sendVideo(isKey, width, height, info.presentationTimeUs, payload)
            }
          }
        } catch (_: Throwable) {
          break
        } finally {
          try {
            codec.releaseOutputBuffer(outIdx, false)
          } catch (_: Throwable) {}
        }
      }
    }, name)
    thread.isDaemon = true
    thread.start()
    return thread
  }

  private fun containsSpsNal(annexB: ByteArray): Boolean {
    var i = 0
    val len = annexB.size
    while (i + 4 < len) {
      var start = -1
      if (annexB[i].toInt() == 0 && annexB[i + 1].toInt() == 0 && annexB[i + 2].toInt() == 1) {
        start = i + 3
      } else if (
        i + 4 < len &&
        annexB[i].toInt() == 0 &&
        annexB[i + 1].toInt() == 0 &&
        annexB[i + 2].toInt() == 0 &&
        annexB[i + 3].toInt() == 1
      ) {
        start = i + 4
      }
      if (start in 0 until len && (annexB[start].toInt() and 0x1f) == 7) {
        return true
      }
      i++
    }
    return false
  }

  private fun chooseBestCameraSize(sizes: Array<Size>, reqWidth: Int, reqHeight: Int): Size {
    val targetLong = max(reqWidth, reqHeight).coerceAtLeast(320)
    val targetShort = min(reqWidth, reqHeight).coerceAtLeast(240)
    val fitting = sizes.filter {
      max(it.width, it.height) <= targetLong && min(it.width, it.height) <= targetShort
    }
    if (fitting.isNotEmpty()) {
      return fitting.maxBy { it.width.toLong() * it.height.toLong() }
    }
    return sizes.minBy {
      abs(max(it.width, it.height) - targetLong) + abs(min(it.width, it.height) - targetShort)
    }
  }

  private fun chooseBestFpsRange(ranges: Array<Range<Int>>?, targetFps: Int): Range<Int>? {
    if (ranges.isNullOrEmpty()) return null
    val capped = ranges.filter { it.upper <= targetFps + 1 }
    if (capped.isNotEmpty()) {
      return capped.maxWithOrNull(compareBy({ it.upper }, { it.lower }))
    }
    return ranges.minByOrNull { abs(it.upper - targetFps) }
  }

  private fun currentDisplayMetrics(): Triple<Int, Int, Int> {
    val dpi = activity.resources.displayMetrics.densityDpi
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      val bounds = activity.windowManager.currentWindowMetrics.bounds
      return Triple(bounds.width().coerceAtLeast(360), bounds.height().coerceAtLeast(640), dpi)
    }
    val dm = DisplayMetrics()
    @Suppress("DEPRECATION")
    activity.windowManager.defaultDisplay.getRealMetrics(dm)
    return Triple(dm.widthPixels.coerceAtLeast(360), dm.heightPixels.coerceAtLeast(640), dpi)
  }

  private fun fitAspectWithinBounds(srcW: Int, srcH: Int, reqW: Int, reqH: Int): Pair<Int, Int> {
    if (reqW <= 0 || reqH <= 0) {
      return srcW to srcH
    }
    val maxLong = max(reqW, reqH).toDouble()
    val maxShort = min(reqW, reqH).toDouble()
    val srcLong = max(srcW, srcH).toDouble()
    val srcShort = min(srcW, srcH).toDouble()
    val scale = min(1.0, min(maxLong / srcLong, maxShort / srcShort))
    val outW = (srcW * scale).toInt().coerceAtLeast(16)
    val outH = (srcH * scale).toInt().coerceAtLeast(16)
    return outW to outH
  }

  private data class Tuple4<A, B, C, D>(val a: A, val b: B, val c: C, val d: D)
}
