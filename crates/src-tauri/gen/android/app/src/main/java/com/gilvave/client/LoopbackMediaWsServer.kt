package com.gilvave.client

import android.util.Base64
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.ArrayDeque
import java.util.concurrent.LinkedBlockingDeque
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Localhost RFC-6455 binary WebSocket server speaking the 14-byte framing
 * expected by `crates/ui/src/voice/native_stream_bridge.rs`.
 */
class LoopbackMediaWsServer {
  companion object {
    private const val WS_MAGIC = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
    private const val PRECONNECT_QUEUE_CAP = 48
    private const val SEND_QUEUE_CAP = 96

    private fun generateToken(): String {
      val bytes = ByteArray(32)
      SecureRandom().nextBytes(bytes)
      val sb = StringBuilder(64)
      for (b in bytes) {
        sb.append(String.format("%02x", b))
      }
      return sb.toString()
    }
  }

  val authToken: String = generateToken()
  private val serverSocket = ServerSocket(0, 4, InetAddress.getByName("127.0.0.1"))
  val port: Int = serverSocket.localPort

  private val running = AtomicBoolean(true)
  private val stateLock = Any()
  private var latestKeyframe: ByteArray? = null
  private val preconnectQueue = ArrayDeque<ByteArray>(PRECONNECT_QUEUE_CAP)

  private val outboundQueue = LinkedBlockingDeque<QueuedPacket>(SEND_QUEUE_CAP)
  @Volatile
  private var hasActiveClient = false

  @Volatile
  private var activeClientSocket: Socket? = null

  private data class QueuedPacket(
    val isVideoKeyframe: Boolean,
    val isAudio: Boolean,
    val payload: ByteArray
  )

  private val acceptThread = Thread({
    while (running.get()) {
      try {
        val client = serverSocket.accept()
        client.tcpNoDelay = true
        handleClientConnection(client)
      } catch (_: IOException) {
        if (!running.get()) break
      } catch (_: Throwable) {
        // Keep server resilient if a malformed probe disconnects early.
      }
    }
  }, "GilvaveLoopbackWsAccept")

  init {
    acceptThread.isDaemon = true
    acceptThread.start()
  }

  fun sendVideo(isKey: Boolean, width: Int, height: Int, tsUs: Long, annexB: ByteArray) {
    if (!running.get() || annexB.isEmpty()) return
    val packet = ByteArray(14 + annexB.size)
    val buf = ByteBuffer.wrap(packet).order(ByteOrder.LITTLE_ENDIAN)
    buf.put(0x01.toByte())
    buf.put((if (isKey) 1 else 0).toByte())
    buf.putShort(width.coerceIn(0, 65535).toShort())
    buf.putShort(height.coerceIn(0, 65535).toShort())
    buf.putLong(tsUs)
    System.arraycopy(annexB, 0, packet, 14, annexB.size)

    synchronized(stateLock) {
      if (isKey) {
        latestKeyframe = packet
      }
      if (!hasActiveClient) {
        if (preconnectQueue.size >= PRECONNECT_QUEUE_CAP) {
          preconnectQueue.pollFirst()
        }
        preconnectQueue.addLast(packet)
        return
      }
    }

    enqueuePacket(QueuedPacket(isVideoKeyframe = isKey, isAudio = false, payload = packet))
  }

  fun sendAudioPcmFloat(
    channels: Int,
    sampleRate: Int,
    tsUs: Long,
    samples: FloatArray,
    sampleCount: Int
  ) {
    if (!running.get() || sampleCount <= 0 || channels <= 0) return
    val byteCount = sampleCount * 4
    val packet = ByteArray(14 + byteCount)
    val buf = ByteBuffer.wrap(packet).order(ByteOrder.LITTLE_ENDIAN)
    buf.put(0x02.toByte())
    buf.put(channels.coerceIn(1, 255).toByte())
    buf.putInt(sampleRate)
    buf.putLong(tsUs)
    val floatView = buf.slice().order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer()
    floatView.put(samples, 0, sampleCount)

    synchronized(stateLock) {
      if (!hasActiveClient) return
    }
    enqueuePacket(QueuedPacket(isVideoKeyframe = false, isAudio = true, payload = packet))
  }

  fun sendEnded() {
    val packet = byteArrayOf(0x03.toByte(), 0x00.toByte())
    synchronized(stateLock) {
      if (!hasActiveClient) return
    }
    outboundQueue.offerLast(QueuedPacket(isVideoKeyframe = true, isAudio = false, payload = packet))
  }

  fun close() {
    if (!running.compareAndSet(true, false)) return
    sendEnded()
    hasActiveClient = false
    try {
      activeClientSocket?.close()
    } catch (_: IOException) {}
    activeClientSocket = null
    try {
      serverSocket.close()
    } catch (_: IOException) {}
  }

  private fun enqueuePacket(pkt: QueuedPacket) {
    if (outboundQueue.offerLast(pkt)) return
    // Bounded backpressure: drop older non-keyframe packets before falling behind.
    if (!pkt.isVideoKeyframe) {
      return
    }
    while (outboundQueue.size >= SEND_QUEUE_CAP) {
      outboundQueue.pollFirst()
    }
    outboundQueue.offerLast(pkt)
  }

  private fun handleClientConnection(socket: Socket) {
    val input = BufferedInputStream(socket.getInputStream())
    val output = BufferedOutputStream(socket.getOutputStream())
    val headers = readHttpHeaders(input)
    if (headers == null) {
      socket.close()
      return
    }

    val requestLine = headers.first
    val headerMap = headers.second
    val pathPart = requestLine.split(' ').getOrNull(1) ?: ""
    val token = extractQueryParam(pathPart, "token") ?: ""
    val tokenOk = MessageDigest.isEqual(
      token.toByteArray(Charsets.UTF_8),
      authToken.toByteArray(Charsets.UTF_8)
    )
    val wsKey = headerMap["sec-websocket-key"]
    if (!tokenOk || wsKey.isNullOrEmpty()) {
      output.write("HTTP/1.1 401 Unauthorized\r\nConnection: close\r\n\r\n".toByteArray(Charsets.UTF_8))
      output.flush()
      socket.close()
      return
    }

    val acceptHash = MessageDigest.getInstance("SHA-1")
      .digest((wsKey.trim() + WS_MAGIC).toByteArray(Charsets.UTF_8))
    val acceptB64 = Base64.encodeToString(acceptHash, Base64.NO_WRAP)
    val response = (
      "HTTP/1.1 101 Switching Protocols\r\n" +
        "Upgrade: websocket\r\n" +
        "Connection: Upgrade\r\n" +
        "Sec-WebSocket-Accept: $acceptB64\r\n\r\n"
      ).toByteArray(Charsets.UTF_8)
    output.write(response)
    output.flush()

    val previous = activeClientSocket
    activeClientSocket = socket
    try {
      previous?.close()
    } catch (_: IOException) {}

    outboundQueue.clear()
    val initialFrames = mutableListOf<ByteArray>()
    synchronized(stateLock) {
      hasActiveClient = true
      val buffered = preconnectQueue.toList()
      preconnectQueue.clear()
      val key = latestKeyframe
      if (key != null && buffered.none { it === key }) {
        initialFrames.add(key)
      }
      initialFrames.addAll(buffered)
    }

    val writeLock = Any()
    try {
      for (frame in initialFrames) {
        writeWsFrame(output, 0x82, frame, writeLock)
      }
    } catch (_: IOException) {
      closeClient(socket)
      return
    }

    val clientAlive = AtomicBoolean(true)
    val writerThread = Thread({
      try {
        while (running.get() && clientAlive.get() && activeClientSocket === socket) {
          val pkt = outboundQueue.pollFirst(200, TimeUnit.MILLISECONDS) ?: continue
          writeWsFrame(output, 0x82, pkt.payload, writeLock)
        }
      } catch (_: InterruptedException) {
      } catch (_: IOException) {
      } finally {
        clientAlive.set(false)
        try {
          socket.close()
        } catch (_: IOException) {}
      }
    }, "GilvaveLoopbackWsWriter")
    writerThread.isDaemon = true
    writerThread.start()

    try {
      readClientControlFrames(input, output, writeLock)
    } catch (_: IOException) {
    } finally {
      clientAlive.set(false)
      writerThread.interrupt()
      closeClient(socket)
    }
  }

  private fun closeClient(socket: Socket) {
    synchronized(stateLock) {
      if (activeClientSocket === socket) {
        hasActiveClient = false
        activeClientSocket = null
      }
    }
    try {
      socket.close()
    } catch (_: IOException) {}
  }

  private fun writeWsFrame(
    output: BufferedOutputStream,
    firstByte: Int,
    payload: ByteArray,
    writeLock: Any
  ) {
    synchronized(writeLock) {
      val len = payload.size
      val header = ByteArrayOutputStream(10)
      header.write(firstByte)
      when {
        len <= 125 -> header.write(len)
        len <= 65535 -> {
          header.write(126)
          header.write((len ushr 8) and 0xFF)
          header.write(len and 0xFF)
        }
        else -> {
          header.write(127)
          val longLen = len.toLong()
          for (shift in 56 downTo 0 step 8) {
            header.write(((longLen ushr shift) and 0xFFL).toInt())
          }
        }
      }
      output.write(header.toByteArray())
      output.write(payload)
      output.flush()
    }
  }

  private fun readClientControlFrames(
    input: BufferedInputStream,
    output: BufferedOutputStream,
    writeLock: Any
  ) {
    while (running.get()) {
      val b0 = input.read()
      if (b0 < 0) break
      val b1 = input.read()
      if (b1 < 0) break
      val opcode = b0 and 0x0F
      val masked = (b1 and 0x80) != 0
      var len = (b1 and 0x7F).toLong()
      if (len == 126L) {
        val hi = input.read()
        val lo = input.read()
        if (hi < 0 || lo < 0) break
        len = ((hi shl 8) or lo).toLong()
      } else if (len == 127L) {
        var acc = 0L
        for (i in 0 until 8) {
          val v = input.read()
          if (v < 0) return
          acc = (acc shl 8) or v.toLong()
        }
        len = acc
      }
      if (len > 1024L * 1024L) break

      val mask = if (masked) {
        val m = ByteArray(4)
        if (!readExact(input, m)) break
        m
      } else {
        null
      }

      val payload = ByteArray(len.toInt())
      if (payload.isNotEmpty() && !readExact(input, payload)) break
      if (mask != null) {
        for (i in payload.indices) {
          payload[i] = (payload[i].toInt() xor mask[i % 4].toInt()).toByte()
        }
      }

      when (opcode) {
        0x8 -> {
          try {
            writeWsFrame(output, 0x88, ByteArray(0), writeLock)
          } catch (_: IOException) {}
          break
        }
        0x9 -> {
          writeWsFrame(output, 0x8A, payload, writeLock)
        }
      }
    }
  }

  private fun readExact(input: BufferedInputStream, dst: ByteArray): Boolean {
    var off = 0
    while (off < dst.size) {
      val read = input.read(dst, off, dst.size - off)
      if (read < 0) return false
      off += read
    }
    return true
  }

  private fun readHttpHeaders(input: BufferedInputStream): Pair<String, Map<String, String>>? {
    val raw = ByteArrayOutputStream()
    var prev3 = 0
    var prev2 = 0
    var prev1 = 0
    while (raw.size() < 8192) {
      val b = input.read()
      if (b < 0) return null
      raw.write(b)
      if (prev3 == '\r'.code && prev2 == '\n'.code && prev1 == '\r'.code && b == '\n'.code) {
        break
      }
      prev3 = prev2
      prev2 = prev1
      prev1 = b
    }
    val text = raw.toString(Charsets.UTF_8.name())
    val lines = text.split("\r\n").filter { it.isNotEmpty() }
    if (lines.isEmpty()) return null
    val map = mutableMapOf<String, String>()
    for (i in 1 until lines.size) {
      val idx = lines[i].indexOf(':')
      if (idx > 0) {
        val name = lines[i].substring(0, idx).trim().lowercase()
        val value = lines[i].substring(idx + 1).trim()
        map[name] = value
      }
    }
    return lines[0] to map
  }

  private fun extractQueryParam(url: String, key: String): String? {
    val qIdx = url.indexOf('?')
    if (qIdx < 0 || qIdx + 1 >= url.length) return null
    val query = url.substring(qIdx + 1)
    for (pair in query.split('&')) {
      val eq = pair.indexOf('=')
      if (eq > 0 && pair.substring(0, eq) == key) {
        return try {
          URLDecoder.decode(pair.substring(eq + 1), Charsets.UTF_8.name())
        } catch (_: Exception) {
          pair.substring(eq + 1)
        }
      }
    }
    return null
  }
}
