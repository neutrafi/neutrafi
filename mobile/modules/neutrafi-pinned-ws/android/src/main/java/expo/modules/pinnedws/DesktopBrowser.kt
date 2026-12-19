package expo.modules.pinnedws

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import expo.modules.kotlin.Promise
import java.net.Inet4Address
import java.net.InetAddress

/**
 * One mDNS browse for `_neutrafi._tcp` (protocol §3). Services are resolved one
 * at a time, on API 34+ with a service info callback and below with
 * resolveService. The list is returned at the timeout, and discovery is always
 * stopped. All state changes run on the main looper.
 */
internal class DesktopBrowser(context: Context, private val promise: Promise) {
  private val nsd = context.getSystemService(Context.NSD_SERVICE) as NsdManager
  private val mainExecutor = context.mainExecutor
  private val main = Handler(Looper.getMainLooper())
  private val found = ArrayList<Map<String, Any>>()
  private val queued = ArrayDeque<NsdServiceInfo>()
  private val seen = HashSet<String>()
  private var resolving = false
  private var infoCallback: NsdManager.ServiceInfoCallback? = null
  private var started = false
  private var done = false

  private val discovery = object : NsdManager.DiscoveryListener {
    override fun onDiscoveryStarted(serviceType: String) {}
    override fun onDiscoveryStopped(serviceType: String) {}
    override fun onServiceFound(info: NsdServiceInfo) {
      main.post { enqueue(info) }
    }
    override fun onServiceLost(info: NsdServiceInfo) {}
    override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
      main.post { finish("The desktop search could not start.") }
    }
    override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
  }

  fun start(timeoutMs: Long) {
    try {
      nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, discovery)
      started = true
    } catch (error: IllegalArgumentException) {
      promise.reject("browse_failed", error.message ?: "The desktop search could not start.", null)
      return
    }
    main.postDelayed({ finish(null) }, timeoutMs)
  }

  private fun enqueue(info: NsdServiceInfo) {
    if (done || !seen.add(info.serviceName)) return
    queued.addLast(info)
    resolveNext()
  }

  private fun resolveNext() {
    if (done || resolving) return
    val info = queued.removeFirstOrNull() ?: return
    resolving = true
    if (Build.VERSION.SDK_INT >= 34) resolveWithCallback(info) else resolveWithListener(info)
  }

  private fun resolveWithCallback(info: NsdServiceInfo) {
    val callback = object : NsdManager.ServiceInfoCallback {
      override fun onServiceUpdated(resolved: NsdServiceInfo) {
        main.post { settle(resolved) }
      }
      override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
        main.post { settle(null) }
      }
      override fun onServiceLost() {}
      override fun onServiceInfoCallbackUnregistered() {}
    }
    infoCallback = callback
    try {
      nsd.registerServiceInfoCallback(info, mainExecutor, callback)
    } catch (error: IllegalArgumentException) {
      settle(null)
    }
  }

  @Suppress("DEPRECATION")
  private fun resolveWithListener(info: NsdServiceInfo) {
    try {
      nsd.resolveService(info, object : NsdManager.ResolveListener {
        override fun onResolveFailed(failed: NsdServiceInfo, errorCode: Int) {
          main.post { settle(null) }
        }
        override fun onServiceResolved(resolved: NsdServiceInfo) {
          main.post { settle(resolved) }
        }
      })
    } catch (error: IllegalArgumentException) {
      settle(null)
    }
  }

  /** Ends one resolve; a late callback after it ended is ignored. */
  private fun settle(info: NsdServiceInfo?) {
    if (done || !resolving) return
    resolving = false
    infoCallback?.let { runCatching { nsd.unregisterServiceInfoCallback(it) } }
    infoCallback = null
    if (info != null) {
      val host = hostOf(info)
      if (host != null) {
        found.add(
          mapOf(
            "name" to info.serviceName,
            "host" to host,
            "port" to info.port,
            "txt" to txtOf(info),
          ),
        )
      }
    }
    resolveNext()
  }

  private fun finish(error: String?) {
    if (done) return
    done = true
    main.removeCallbacksAndMessages(null)
    queued.clear()
    infoCallback?.let { runCatching { nsd.unregisterServiceInfoCallback(it) } }
    infoCallback = null
    if (started) runCatching { nsd.stopServiceDiscovery(discovery) }
    if (error != null) promise.reject("browse_failed", error, null) else promise.resolve(found)
  }

  companion object {
    private const val SERVICE_TYPE = "_neutrafi._tcp."

    private fun hostOf(info: NsdServiceInfo): String? {
      val addresses: List<InetAddress> =
        if (Build.VERSION.SDK_INT >= 34) info.hostAddresses else listOfNotNull(info.host)
      return (addresses.firstOrNull { it is Inet4Address } ?: addresses.firstOrNull())?.hostAddress
    }

    private fun txtOf(info: NsdServiceInfo): Map<String, String> =
      info.attributes.mapValues { (_, value) -> value?.toString(Charsets.UTF_8) ?: "" }
  }
}
