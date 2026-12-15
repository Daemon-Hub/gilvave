package com.gilvave.client

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import androidx.core.content.ContextCompat

class VoiceMediaService : Service() {
  companion object {
    const val CHANNEL_ID = "gilvave_voice_call"
    const val NOTIFICATION_ID = 4201
    const val ACTION_START = "com.gilvave.client.action.START_VOICE"
    const val ACTION_STOP = "com.gilvave.client.action.STOP_VOICE"
    const val EXTRA_WITH_CAMERA = "with_camera"
    const val EXTRA_WITH_SCREEN_PROJECTION = "with_screen_projection"

    private val mainHandler = Handler(Looper.getMainLooper())
    private val readyLock = Any()

    @Volatile
    var isProjectionForegroundReady: Boolean = false
      private set

    private val projectionReadyCallbacks = mutableListOf<() -> Unit>()

    fun startForVoice(
      context: Context,
      withCamera: Boolean,
      withProjection: Boolean,
      onProjectionReady: (() -> Unit)? = null
    ) {
      if (withProjection && onProjectionReady != null) {
        var alreadyReady = false
        synchronized(readyLock) {
          if (isProjectionForegroundReady) {
            alreadyReady = true
          } else {
            projectionReadyCallbacks.add(onProjectionReady)
          }
        }
        if (alreadyReady) {
          mainHandler.post { onProjectionReady() }
        }
      }

      val intent = Intent(context, VoiceMediaService::class.java).apply {
        action = ACTION_START
        putExtra(EXTRA_WITH_CAMERA, withCamera)
        putExtra(EXTRA_WITH_SCREEN_PROJECTION, withProjection)
      }
      ContextCompat.startForegroundService(context, intent)
    }

    fun stopVoice(context: Context) {
      synchronized(readyLock) {
        isProjectionForegroundReady = false
        projectionReadyCallbacks.clear()
      }
      val intent = Intent(context, VoiceMediaService::class.java).apply {
        action = ACTION_STOP
      }
      context.stopService(intent)
    }

    private fun notifyProjectionReady(ready: Boolean) {
      val callbacks: List<() -> Unit>
      synchronized(readyLock) {
        isProjectionForegroundReady = ready
        callbacks = if (ready && projectionReadyCallbacks.isNotEmpty()) {
          val copy = projectionReadyCallbacks.toList()
          projectionReadyCallbacks.clear()
          copy
        } else {
          emptyList()
        }
      }
      if (callbacks.isNotEmpty()) {
        mainHandler.post {
          for (cb in callbacks) {
            cb()
          }
        }
      }
    }
  }

  override fun onCreate() {
    super.onCreate()
    ensureNotificationChannel()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == ACTION_STOP) {
      notifyProjectionReady(false)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
        stopForeground(STOP_FOREGROUND_REMOVE)
      } else {
        @Suppress("DEPRECATION")
        stopForeground(true)
      }
      stopSelf()
      return START_NOT_STICKY
    }

    val withCamera = intent?.getBooleanExtra(EXTRA_WITH_CAMERA, false) == true
    val withProjection = intent?.getBooleanExtra(EXTRA_WITH_SCREEN_PROJECTION, false) == true
    val notification = buildNotification(withProjection)

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      var serviceTypes = 0
      val hasMicPerm = ContextCompat.checkSelfPermission(
        this,
        Manifest.permission.RECORD_AUDIO
      ) == PackageManager.PERMISSION_GRANTED
      if (hasMicPerm) {
        serviceTypes = serviceTypes or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
      }

      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && withCamera) {
        val hasCamPerm = ContextCompat.checkSelfPermission(
          this,
          Manifest.permission.CAMERA
        ) == PackageManager.PERMISSION_GRANTED
        if (hasCamPerm) {
          serviceTypes = serviceTypes or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        }
      }

      if (withProjection) {
        serviceTypes = serviceTypes or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
      }

      try {
        if (serviceTypes != 0) {
          startForeground(NOTIFICATION_ID, notification, serviceTypes)
        } else if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
          startForeground(NOTIFICATION_ID, notification)
        }
      } catch (_: SecurityException) {
        notifyProjectionReady(false)
        stopSelf()
        return START_NOT_STICKY
      }
    } else {
      startForeground(NOTIFICATION_ID, notification)
    }

    notifyProjectionReady(withProjection)
    return START_NOT_STICKY
  }

  override fun onDestroy() {
    notifyProjectionReady(false)
    super.onDestroy()
  }

  override fun onBind(intent: Intent?): IBinder? = null

  private fun ensureNotificationChannel() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val manager = getSystemService(NotificationManager::class.java) ?: return
      val channel = NotificationChannel(
        CHANNEL_ID,
        "Голосовые звонки и трансляция",
        NotificationManager.IMPORTANCE_LOW
      )
      channel.description = "Удерживает активное голосовое соединение и трансляцию экрана"
      manager.createNotificationChannel(channel)
    }
  }

  private fun buildNotification(withProjection: Boolean): Notification {
    val text = if (withProjection) {
      "Идёт голосовой звонок и демонстрация экрана"
    } else {
      "Идёт голосовой звонок"
    }
    return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      Notification.Builder(this, CHANNEL_ID)
        .setContentTitle("Gilvave")
        .setContentText(text)
        .setSmallIcon(R.mipmap.ic_launcher)
        .setOngoing(true)
        .build()
    } else {
      @Suppress("DEPRECATION")
      Notification.Builder(this)
        .setContentTitle("Gilvave")
        .setContentText(text)
        .setSmallIcon(R.mipmap.ic_launcher)
        .setOngoing(true)
        .build()
    }
  }
}
