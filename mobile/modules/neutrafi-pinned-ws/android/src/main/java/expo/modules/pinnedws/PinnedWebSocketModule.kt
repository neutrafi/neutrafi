package expo.modules.pinnedws

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.util.Base64
import androidx.core.content.ContextCompat
import expo.modules.kotlin.Promise
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

/**
 * Local Expo module for Neutrafi Remote.
 *
 * OkHttp performs the WebSocket upgrade while [PinnedTrustManager] checks the
 * DER leaf certificate SHA-256 against the pairing pin. AudioRecord captures
 * 48 kHz mono float32 for the NFRP capture upload.
 */
class PinnedWebSocketModule : Module() {
  private val sockets = ConcurrentHashMap<String, PinnedSocket>()
  private val recorders = ConcurrentHashMap<String, FloatRecorder>()

  override fun definition() = ModuleDefinition {
    Name("NeutrafiPinnedWs")
    Events("onMessage", "onClose")

    AsyncFunction("connect") { id: String, url: String, fingerprint: String, promise: Promise ->
      if (!Regex("^sha256:[0-9a-f]{64}$").matches(fingerprint.lowercase())) {
        promise.reject("invalid_argument", "The certificate pin must be sha256:<64 lowercase hex>.")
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
      sockets.remove(id)?.close()
    }

    AsyncFunction("record") { id: String, durationMs: Int, promise: Promise ->
      val context = appContext.reactContext
      if (context == null) {
        promise.reject("capture_failed", "The Android context is unavailable.")
        return@AsyncFunction
      }
      if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) !=
        PackageManager.PERMISSION_GRANTED
      ) {
        promise.reject("permission_denied", "Microphone permission was denied.")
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
        promise.reject("capture_failed", error.message ?: "Microphone capture failed.")
      } finally {
        recorders.remove(id)
      }
    }

    Function("stopRecording") { id: String ->
      recorders.remove(id)?.cancel()
    }
  }
}

private class PinnedTrustManager(private val expectedPin: String) : X509TrustManager {
  override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
    throw CertificateException("Client certificates are not used by NFRP.")
  }

  override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
    val certificate = chain?.firstOrNull()
      ?: throw CertificateException("The desktop did not present a certificate.")
    val digest = MessageDigest.getInstance("SHA-256").digest(certificate.encoded)
    val pin = "sha256:" + digest.joinToString("") { byte ->
      "%02x".format(byte.toInt() and 0xff)
    }
    if (pin != expectedPin) {
      throw CertificateException("pin_mismatch")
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
            promise.reject("connection_failed", error.message ?: "The desktop did not accept TLS.")
          }
          onClose(error.message ?: "closed")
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
