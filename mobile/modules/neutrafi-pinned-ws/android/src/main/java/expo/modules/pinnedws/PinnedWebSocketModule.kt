package expo.modules.pinnedws

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.util.Base64
import android.view.WindowManager
import androidx.core.content.ContextCompat
import expo.modules.kotlin.Promise
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString.Companion.toByteString
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

/**
 * Local Expo module for Neutrafi Remote.
 *
 * OkHttp performs the WebSocket upgrade while [PinnedTrustManager] checks the
 * DER leaf certificate SHA-256 against the pairing pin. AudioRecord captures
 * 48 kHz mono float32 for the NFRP capture upload, and streams it as binary
 * `OVS1` frames for the v1.3 mic stream.
 */
class PinnedWebSocketModule : Module() {
  private val sockets = ConcurrentHashMap<String, PinnedSocket>()
  private val recorders = ConcurrentHashMap<String, FloatRecorder>()
  private val streamers = ConcurrentHashMap<String, MicStreamer>()

  override fun definition() = ModuleDefinition {
    Name("NeutrafiPinnedWs")
    Events("onMessage", "onClose", "onMicStreamEnd")

    AsyncFunction("connect") { id: String, url: String, fingerprint: String, promise: Promise ->
      if (!Regex("^sha256:[0-9a-f]{64}$").matches(fingerprint.lowercase())) {
        promise.reject("invalid_argument", "The certificate pin must be sha256:<64 lowercase hex>.", null)
        return@AsyncFunction
      }
      sockets.remove(id)?.close()
      val socket = PinnedSocket(
        id = id,
        fingerprint = fingerprint.lowercase(),
        onMessage = { text -> sendEvent("onMessage", mapOf("id" to id, "data" to text)) },
        onClose = { reason -> sendEvent("onClose", mapOf("id" to id, "reason" to reason)) }
      )
      sockets[id] = socket
      socket.connect(url, promise)
    }

    Function("send") { id: String, text: String ->
      sockets[id]?.send(text)
    }

    Function("close") { id: String ->
      streamers.remove(id)?.stop()
      sockets.remove(id)?.close()
    }

    AsyncFunction("record") { id: String, durationMs: Int, promise: Promise ->
      val context = appContext.reactContext
      if (context == null) {
        promise.reject("capture_failed", "The Android context is unavailable.", null)
        return@AsyncFunction
      }
      if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) !=
        PackageManager.PERMISSION_GRANTED
      ) {
        promise.reject("permission_denied", "Microphone permission was denied.", null)
        return@AsyncFunction
      }
      val recorder = FloatRecorder()
      recorders[id] = recorder
      try {
        val base64 = recorder.record(durationMs, measurementAudioSource(context))
        if (recorder.isCancelled()) {
          promise.resolve("")
        } else {
          promise.resolve(base64)
        }
      } catch (error: Exception) {
        promise.reject("capture_failed", error.message ?: "Microphone capture failed.", null)
      } finally {
        recorders.remove(id)
      }
      // Expo runs all async functions of all modules on one thread by default,
      // and this one waits for the whole recording.
    }.runOnQueue(appContext.backgroundCoroutineScope)

    Function("stopRecording") { id: String ->
      recorders.remove(id)?.cancel()
    }

    AsyncFunction("startMicStream") { id: String, streamNo: Int, frameSamples: Int, maxSeconds: Int, promise: Promise ->
      val context = appContext.reactContext
      if (context == null) {
        promise.reject("capture_failed", "The Android context is unavailable.", null)
        return@AsyncFunction
      }
      if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) !=
        PackageManager.PERMISSION_GRANTED
      ) {
        promise.reject("permission_denied", "Microphone permission was denied.", null)
        return@AsyncFunction
      }
      if (streamNo !in 1..65_535 || frameSamples !in 480..4_800 || maxSeconds !in 1..900) {
        promise.reject("invalid_argument", "The mic stream request is out of range.", null)
        return@AsyncFunction
      }
      val socket = sockets[id]
      if (socket == null) {
        promise.reject("not_connected", "The desktop connection is not open.", null)
        return@AsyncFunction
      }
      streamers.remove(id)?.stop()
      lateinit var streamer: MicStreamer
      streamer = MicStreamer(
        streamNo = streamNo,
        frameSamples = frameSamples,
        maxSeconds = maxSeconds,
        send = { bytes -> socket.sendBytes(bytes) },
        queuedBytes = { socket.queueSize() },
        onEnd = { reason ->
          streamers.remove(id, streamer)
          sendEvent("onMicStreamEnd", mapOf("id" to id, "streamNo" to streamNo, "reason" to reason))
        }
      )
      try {
        streamer.start(measurementAudioSource(context))
        streamers[id] = streamer
        promise.resolve(null)
      } catch (error: Exception) {
        promise.reject("capture_failed", error.message ?: "The microphone could not be opened.", null)
      }
    }

    AsyncFunction("browse") { timeoutMs: Int, promise: Promise ->
      val context = appContext.reactContext
      if (context == null) {
        promise.reject("browse_failed", "The Android context is unavailable.", null)
        return@AsyncFunction
      }
      DesktopBrowser(context, promise).start(timeoutMs.coerceIn(500, 10_000).toLong())
    }

    Function("stopMicStream") { id: String ->
      streamers.remove(id)?.stop()
    }

    // 32 random bytes as hex for the check number of a pairing (protocol §6.1).
    Function("randomNonce") {
      val bytes = ByteArray(32)
      SecureRandom().nextBytes(bytes)
      bytes.joinToString("") { "%02x".format(it) }
    }

    // Keeps the screen awake while a survey locates or measures (D22). Window flags are
    // set on the UI thread.
    Function("keepAwake") { on: Boolean ->
      appContext.currentActivity?.let { activity ->
        activity.runOnUiThread {
          if (on) {
            activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
          } else {
            activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
          }
        }
      }
    }
  }
}

private class PinMismatchException : CertificateException("pin_mismatch")

private fun parsePin(fingerprint: String): ByteArray {
  val match = Regex("^sha256:([0-9a-f]{64})$").matchEntire(fingerprint.lowercase())
    ?: throw CertificateException("invalid_pin")
  val hex = match.groupValues[1]
  return ByteArray(32) { index ->
    hex.substring(index * 2, index * 2 + 2).toInt(16).toByte()
  }
}

private class PinnedTrustManager(expectedPin: String) : X509TrustManager {
  private val expected: ByteArray = parsePin(expectedPin)

  override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
    throw CertificateException("Client certificates are not used by NFRP.")
  }

  override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
    val certificate = chain?.firstOrNull()
      ?: throw CertificateException("The desktop did not present a certificate.")
    val digest = MessageDigest.getInstance("SHA-256").digest(certificate.encoded)
    if (!MessageDigest.isEqual(digest, expected)) {
      throw PinMismatchException()
    }
  }

  override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
}

private class PinnedSocket(
  private val id: String,
  fingerprint: String,
  private val onMessage: (String) -> Unit,
  private val onClose: (String) -> Unit
) {
  private val opened = AtomicBoolean(false)
  private var socket: WebSocket? = null
  private val client: OkHttpClient

  init {
    val trustManager = PinnedTrustManager(fingerprint)
    val sslContext = SSLContext.getInstance("TLS")
    sslContext.init(null, arrayOf<TrustManager>(trustManager), null)
    client = OkHttpClient.Builder()
      .sslSocketFactory(sslContext.socketFactory, trustManager)
      .hostnameVerifier { _, _ -> true }
      .pingInterval(10, TimeUnit.SECONDS)
      .build()
  }

  fun connect(url: String, promise: Promise) {
    val request = Request.Builder().url(url).build()
    socket = client.newWebSocket(
      request,
      object : WebSocketListener() {
        override fun onOpen(webSocket: WebSocket, response: Response) {
          if (opened.compareAndSet(false, true)) {
            promise.resolve(null)
          }
        }

        override fun onMessage(webSocket: WebSocket, text: String) {
          onMessage(text)
        }

        override fun onFailure(webSocket: WebSocket, error: Throwable, response: Response?) {
          if (!opened.get()) {
            val pinMismatch = generateSequence(error) { it.cause }.any {
              it is PinMismatchException ||
                (it is CertificateException && it.message == "pin_mismatch")
            }
            if (pinMismatch) {
              promise.reject(
                "pin_mismatch",
                "The desktop certificate does not match the pairing pin. Re-pair on the desktop.",
                null
              )
            } else {
              promise.reject("connection_failed", error.message ?: "The desktop did not accept TLS.", null)
            }
          }
          onClose(error.message ?: "closed")
        }

        // OkHttp reports onClosed only after this side has closed as well.
        override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
          webSocket.close(1000, null)
        }

        override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
          onClose(reason.ifBlank { "closed" })
        }
      }
    )
  }

  fun send(text: String) {
    socket?.send(text)
  }

  fun sendBytes(bytes: ByteArray): Boolean = socket?.send(bytes.toByteString()) ?: false

  fun queueSize(): Long = socket?.queueSize() ?: 0L

  fun close() {
    socket?.close(1000, "closed")
    client.dispatcher.executorService.shutdown()
  }
}

/**
 * Prefer the unprocessed source: it skips noise suppression and automatic
 * gain, which would distort a measurement. VOICE_RECOGNITION is the fallback
 * that most devices also leave unprocessed.
 */
private fun measurementAudioSource(context: Context): Int {
  val audioManager = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
  val unprocessed =
    audioManager?.getProperty(AudioManager.PROPERTY_SUPPORT_AUDIO_SOURCE_UNPROCESSED)
  return if (unprocessed == "true") {
    MediaRecorder.AudioSource.UNPROCESSED
  } else {
    MediaRecorder.AudioSource.VOICE_RECOGNITION
  }
}

private const val MICROPHONE_STOPPED =
  "The microphone stopped, for example for a call. Join the survey again to continue."

/**
 * Whether Android gives this recorder only silence, for example during a call:
 * reads go on as usual then. Android 9 and older do not say so.
 */
private fun AudioRecord.isSilenced(): Boolean =
  Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
    activeRecordingConfiguration?.isClientSilenced == true

private class FloatRecorder {
  private val cancelled = AtomicBoolean(false)

  @Volatile
  private var audioRecord: AudioRecord? = null

  fun isCancelled(): Boolean = cancelled.get()

  fun cancel() {
    cancelled.set(true)
    try {
      audioRecord?.stop()
    } catch (_: IllegalStateException) {
      // Already stopped by the capture loop.
    }
  }

  @SuppressLint("MissingPermission")
  fun record(durationMs: Int, audioSource: Int): String {
    val sampleRate = 48_000
    val minBuffer = AudioRecord.getMinBufferSize(
      sampleRate,
      AudioFormat.CHANNEL_IN_MONO,
      AudioFormat.ENCODING_PCM_FLOAT
    )
    if (minBuffer <= 0) {
      throw IllegalStateException("The microphone does not support 48 kHz float capture.")
    }
    val audio = AudioRecord(
      audioSource,
      sampleRate,
      AudioFormat.CHANNEL_IN_MONO,
      AudioFormat.ENCODING_PCM_FLOAT,
      maxOf(minBuffer, sampleRate)
    )
    if (audio.state != AudioRecord.STATE_INITIALIZED) {
      audio.release()
      throw IllegalStateException("The microphone could not be opened.")
    }
    audioRecord = audio
    val wanted = sampleRate * durationMs / 1000
    val samples = FloatArray(wanted)
    var offset = 0
    try {
      audio.startRecording()
      while (offset < wanted && !cancelled.get()) {
        val count = minOf(4_096, wanted - offset)
        val read = audio.read(samples, offset, count, AudioRecord.READ_BLOCKING)
        if (read > 0) {
          offset += read
        } else if (read < 0) {
          if (!cancelled.get()) {
            throw IllegalStateException("AudioRecord failed with code $read.")
          }
          break
        }
        if (!cancelled.get() && audio.isSilenced()) {
          throw IllegalStateException(MICROPHONE_STOPPED)
        }
      }
    } finally {
      try {
        audio.stop()
      } catch (_: IllegalStateException) {
        // Already stopped by cancel().
      }
      audio.release()
      audioRecord = null
    }
    if (cancelled.get()) return ""
    if (offset == 0) {
      throw IllegalStateException("No microphone samples were captured.")
    }
    val buffer = ByteBuffer.allocate(offset * 4).order(ByteOrder.LITTLE_ENDIAN)
    for (index in 0 until offset) {
      buffer.putFloat(samples[index])
    }
    return Base64.encodeToString(buffer.array(), Base64.NO_WRAP)
  }
}

/** Drop whole frames while more than about 2 s of audio waits to be sent (§8.6). */
private const val MAX_QUEUED_BYTES = 48_000L * 4 * 2

/**
 * Continuous 48 kHz mono float32 capture sent as binary `OVS1` frames
 * (protocol v1.3 §8.6). `onEnd` reports `final` after maxSeconds or `failed`;
 * it is not called after [stop].
 */
private class MicStreamer(
  private val streamNo: Int,
  private val frameSamples: Int,
  maxSeconds: Int,
  private val send: (ByteArray) -> Boolean,
  private val queuedBytes: () -> Long,
  private val onEnd: (String) -> Unit
) {
  private val stopped = AtomicBoolean(false)
  private val maxSamples = 48_000L * maxSeconds

  @Volatile
  private var audioRecord: AudioRecord? = null

  @SuppressLint("MissingPermission")
  fun start(audioSource: Int) {
    val sampleRate = 48_000
    val minBuffer = AudioRecord.getMinBufferSize(
      sampleRate,
      AudioFormat.CHANNEL_IN_MONO,
      AudioFormat.ENCODING_PCM_FLOAT
    )
    if (minBuffer <= 0) {
      throw IllegalStateException("The microphone does not support 48 kHz float capture.")
    }
    val audio = AudioRecord(
      audioSource,
      sampleRate,
      AudioFormat.CHANNEL_IN_MONO,
      AudioFormat.ENCODING_PCM_FLOAT,
      maxOf(minBuffer, sampleRate)
    )
    if (audio.state != AudioRecord.STATE_INITIALIZED) {
      audio.release()
      throw IllegalStateException("The microphone could not be opened.")
    }
    audioRecord = audio
    audio.startRecording()
    Thread({ run(audio) }, "nf-mic-stream").start()
  }

  fun stop() {
    stopped.set(true)
    try {
      audioRecord?.stop()
    } catch (_: IllegalStateException) {
      // Already stopped by the stream loop.
    }
  }

  private fun run(audio: AudioRecord) {
    val samples = FloatArray(frameSamples)
    var firstSample = 0L
    var reason: String? = null
    try {
      while (!stopped.get()) {
        val wanted = minOf(frameSamples.toLong(), maxSamples - firstSample).toInt()
        var filled = 0
        while (filled < wanted && !stopped.get()) {
          val read = audio.read(samples, filled, wanted - filled, AudioRecord.READ_BLOCKING)
          if (read < 0) {
            throw IllegalStateException("AudioRecord failed with code $read.")
          }
          filled += read
        }
        if (stopped.get()) break
        if (audio.isSilenced()) {
          reason = "failed"
          break
        }
        val final = firstSample + filled >= maxSamples
        // The final frame is never dropped, so the desktop sees the end.
        if (final || queuedBytes() <= MAX_QUEUED_BYTES) {
          if (!send(micFrame(streamNo, firstSample, samples, filled, final))) {
            reason = "failed"
            break
          }
        }
        firstSample += filled
        if (final) {
          reason = "final"
          break
        }
      }
    } catch (_: Exception) {
      reason = "failed"
    } finally {
      try {
        audio.stop()
      } catch (_: IllegalStateException) {
        // Already stopped by stop().
      }
      audio.release()
      audioRecord = null
    }
    if (reason != null && !stopped.get()) {
      onEnd(reason)
    }
  }
}

/** One `OVS1` frame: 32-byte little-endian header, then f32le samples. */
private fun micFrame(
  streamNo: Int,
  firstSample: Long,
  samples: FloatArray,
  count: Int,
  final: Boolean
): ByteArray {
  val buffer = ByteBuffer.allocate(32 + count * 4).order(ByteOrder.LITTLE_ENDIAN)
  buffer.put("OVS1".toByteArray(Charsets.US_ASCII))
  buffer.putInt(32)
  buffer.putInt(streamNo)
  buffer.putInt(if (final) 1 else 0)
  buffer.putLong(firstSample)
  buffer.putLong(System.currentTimeMillis())
  for (index in 0 until count) {
    buffer.putFloat(samples[index])
  }
  return buffer.array()
}
