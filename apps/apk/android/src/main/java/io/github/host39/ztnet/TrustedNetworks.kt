// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.Manifest
import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiManager
import android.provider.Settings
import android.util.Base64
import androidx.work.Data
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequest
import androidx.work.OutOfQuotaPolicy
import androidx.work.PeriodicWorkRequest
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import com.tailscale.ipn.App
import com.tailscale.ipn.IPNService
import com.tailscale.ipn.NetworkChangeCallback
import com.tailscale.ipn.QuickToggleService
import com.tailscale.ipn.StartVPNWorker
import com.tailscale.ipn.UninitializedApp
import com.tailscale.ipn.ui.localapi.Client
import com.tailscale.ipn.ui.model.Ipn
import com.tailscale.ipn.ui.notifier.Notifier
import com.tailscale.ipn.util.TSLog
import io.github.host39.ztnet.ui.Change
import io.github.host39.ztnet.ui.Trusted
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.security.MessageDigest
import java.security.cert.X509Certificate
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import libtailscale.Libtailscale
import org.json.JSONObject

/**
 * Pause At Home (#13, ADR-008): pauses a running tunnel on a trusted network and resumes it on
 * leaving, or with "home": "exit" only turns the exit node off there. The decision and the saved
 * state are in Go (`libtailscale/trusted`); this object reports the network, runs the router check
 * and starts or stops the tunnel.
 *
 * While the app runs, upstream's network callback calls [onNetworkChanged]. While paused, a network
 * request with a PendingIntent and a periodic check wake the app even if Android stopped it.
 */
object TrustedNetworks {
  private const val TAG = "TrustedNetworks"
  private const val PERIODIC_WORK = "ztnet-trusted-check"
  private const val RESUME_WORK = "ztnet-trusted-resume"
  private const val CHECK_TIMEOUT_MS = 3000L

  /** The whole router check: the lookup, the connection and the handshake. */
  private const val CHECK_DEADLINE_MS = 5000L

  /** Whether the member turned ZTNET off, for the starts Android makes by itself. */
  private const val OFF = "off"

  /** Marks the stop intent this object sends, so IPNService does not count it as the member's. */
  const val EXTRA_PAUSE = "io.github.host39.ztnet.TRUSTED_PAUSE"

  private val json = Json { ignoreUnknownKeys = true }
  private val executor = Executors.newSingleThreadExecutor()
  private val checks = Executors.newCachedThreadPool()
  private val pending = AtomicBoolean(false)

  fun dir(context: Context): String =
      File(context.applicationContext.noBackupFilesDir, "trusted").apply { mkdirs() }.absolutePath

  /** Upstream's network callback: the default network changed. Coalesces bursts. */
  @JvmStatic
  fun onNetworkChanged() {
    if (pending.compareAndSet(false, true)) {
      executor.execute {
        pending.set(false)
        evaluate(UninitializedApp.get())
      }
    }
  }

  /** Evaluates on the one worker thread and waits; for the receiver and the periodic check. */
  fun evaluateNow(context: Context) {
    val app = context.applicationContext
    executor.submit { evaluate(app) }.get()
  }

  /**
   * The member's on/off switch, from IPNService. Only the member turns it: off stays off, and on at
   * home waits there while Pause At Home is on.
   */
  @JvmStatic
  fun onMemberSwitch(context: Context, on: Boolean) {
    val app = context.applicationContext
    prefs(app).edit().putBoolean(OFF, !on).apply()
    executor.execute {
      try {
        val before = status(app)
        val left = before.paused
        // Turning it on again while it is paused changes nothing.
        if (!on || left.isEmpty() || before.exitOnly)
            ConnectionLog.add(app, if (on) Change.ON else Change.OFF)
        act(app, Libtailscale.trustedMember(dir(app), Host(app), on, usesExit()), left)
      } catch (e: Exception) {
        TSLog.e(TAG, "Recording the switch failed: $e")
      }
      settled(app)
    }
  }

  /** Whether the tunnel has to stay off: the member turned it off, or it is paused at home. */
  @JvmStatic
  fun staysOff(context: Context): Boolean =
      prefs(context).getBoolean(OFF, false) || pausedAtHome(context)

  /** Whether the whole tunnel is paused, with the member's switch still on. */
  @JvmStatic
  fun pausedAtHome(context: Context): Boolean =
      try {
        status(context).let { it.paused.isNotEmpty() && !it.exitOnly }
      } catch (e: Exception) {
        TSLog.e(TAG, "Reading the trusted networks failed: $e")
        false
      }

  private fun prefs(context: Context) =
      context.getSharedPreferences("ztnet-trusted", Context.MODE_PRIVATE)

  private fun usesExit() = Notifier.prefs.value?.activeExitNodeID != null

  private fun evaluate(context: Context) {
    val app = context.applicationContext
    try {
      App.get()
      val tunnel =
          Notifier.state.value == Ipn.State.Running || Notifier.state.value == Ipn.State.Starting
      val left = status(app).paused
      act(app, Libtailscale.trustedEvaluate(dir(app), Host(app), tunnel, usesExit()), left)
    } catch (e: Exception) {
      TSLog.e(TAG, "Trusted network check failed: $e")
    }
    settled(app)
  }

  /** Does what the decision says. [left] is the network it was paused on before. */
  private fun act(app: Context, action: String, left: String) {
    val now = status(app)
    // Without a name it was the setting, not another network.
    val from = if (now.enabled) left else ""
    when (action) {
      "down" -> {
        if (left.isEmpty()) ConnectionLog.add(app, Change.PAUSED, now.paused)
        pause(app)
      }
      "up" -> {
        ConnectionLog.add(app, Change.RESUMED, from)
        resume(app)
      }
      // Upstream remembers the exit node it turns off and turns that one on again.
      "exit-off" -> {
        if (left.isEmpty()) ConnectionLog.add(app, Change.EXIT_OFF, now.paused)
        Client(App.get().applicationScope).setUseExitNode(false) {}
      }
      "exit-on" -> {
        ConnectionLog.add(app, Change.EXIT_ON, from)
        Client(App.get().applicationScope).setUseExitNode(true) {}
      }
    }
  }

  private fun settled(app: Context) {
    watch(app)
    QuickToggleService.updateTile()
  }

  /**
   * Saves {"enabled","home","networks"} and checks again. While something is paused, a change of
   * what pauses is undone the old way first.
   */
  fun save(context: Context, document: String) {
    val wanted = json.decodeFromString<Trusted>(document)
    val now = status(context)
    if (now.paused.isNotEmpty() && now.exitOnly != wanted.exitOnly) {
      val off = Json.encodeToString(now.copy(enabled = false, paused = ""))
      Libtailscale.trustedSetConfig(dir(context), off)
      evaluateNow(context)
    }
    Libtailscale.trustedSetConfig(dir(context), document)
    evaluateSoon(context)
  }

  /** Evaluates off the main thread, for the control path after a list change. */
  fun evaluateSoon(context: Context) {
    val app = context.applicationContext
    executor.execute { evaluate(app) }
  }

  /** The saved networks and what is paused now. */
  fun status(context: Context): Trusted =
      json.decodeFromString(Libtailscale.trustedStatus(dir(context)))

  /** The current network's Wi-Fi name and default router check, as JSON. */
  fun here(context: Context): String = Host(context.applicationContext).here()

  /** The router check: the pin of the TLS key at host:port on the current network. */
  fun pin(context: Context, check: String): String =
      Host(context.applicationContext).pin(check).ifEmpty {
        throw IllegalStateException("$check does not answer with TLS on this network")
      }

  // With the firewall on, only the tunnel stops: the VPN service stays for firewall-only mode.
  private fun pause(context: Context) {
    TSLog.d(TAG, "Pausing on a trusted network")
    if (Firewall.enabled()) {
      App.get().setWantRunning(false)
    } else {
      val intent =
          Intent(context, IPNService::class.java)
              .setAction(IPNService.ACTION_STOP_VPN)
              .putExtra(EXTRA_PAUSE, true)
      context.startService(intent)
    }
  }

  // The same expedited worker the CONNECT_VPN intent uses, so it works from the background.
  private fun resume(context: Context) {
    TSLog.d(TAG, "Resuming after leaving a trusted network")
    val request =
        OneTimeWorkRequest.Builder(StartVPNWorker::class.java)
            .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
            .setInputData(Data.Builder().putBoolean(StartVPNWorker.AFTER_PAUSE, true).build())
            .build()
    WorkManager.getInstance(context)
        .enqueueUniqueWork(RESUME_WORK, ExistingWorkPolicy.REPLACE, request)
  }

  // Wake-ups only while paused: a network that becomes available, and a periodic check for the
  // move to mobile data that was already up (no new network then). Registering delivers the
  // networks already up at once, so it happens once per pause and boot, never on every check.
  private fun watch(context: Context) {
    val paused = Libtailscale.trustedPaused(dir(context))
    val prefs = prefs(context)
    val boot = Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0)
    val watching = prefs.getInt("watching-boot", -1)
    if (paused == (watching == boot)) return
    val connectivity = context.getSystemService(ConnectivityManager::class.java)
    val intent =
        PendingIntent.getBroadcast(
            context,
            0,
            Intent(context, TrustedNetworkReceiver::class.java),
            // Mutable: Android adds the network to the intent.
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
    val work = WorkManager.getInstance(context)
    if (paused) {
      val request =
          NetworkRequest.Builder()
              .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
              .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
              .build()
      connectivity.registerNetworkCallback(request, intent)
      work.enqueueUniquePeriodicWork(
          PERIODIC_WORK,
          ExistingPeriodicWorkPolicy.KEEP,
          PeriodicWorkRequest.Builder(TrustedNetworkWorker::class.java, 15, TimeUnit.MINUTES)
              .build(),
      )
      prefs.edit().putInt("watching-boot", boot).apply()
    } else {
      try {
        connectivity.unregisterNetworkCallback(intent)
      } catch (_: IllegalArgumentException) {
        // Not registered.
      }
      work.cancelUniqueWork(PERIODIC_WORK)
      prefs.edit().remove("watching-boot").apply()
    }
  }

  private class Host(private val context: Context) : libtailscale.TrustedHost {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)
    private val wifi = context.getSystemService(WifiManager::class.java)
    private val network: Network? by lazy { underlying() }

    override fun network(): String {
      val caps = network?.let { connectivity.getNetworkCapabilities(it) } ?: return "none"
      return if (caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) "mobile" else "local"
    }

    // Android gives the Wi-Fi name only with the location permission (in the background: Allow
    // All The Time) and location turned on; without it the router check decides on its own.
    override fun ssid(): String {
      val caps = network?.let { connectivity.getNetworkCapabilities(it) } ?: return ""
      if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) return ""
      if (
          context.checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) !=
              PackageManager.PERMISSION_GRANTED
      ) {
        return ""
      }
      @Suppress("DEPRECATION") val ssid = wifi.connectionInfo?.ssid ?: return ""
      return if (ssid == WifiManager.UNKNOWN_SSID) "" else ssid.removeSurrounding("\"")
    }

    /** The current network for the Add Trusted Network pop-up: its Wi-Fi name and gateway. */
    fun here(): String {
      val gateway =
          network
              ?.let { connectivity.getLinkProperties(it) }
              ?.routes
              ?.firstOrNull { it.isDefaultRoute && it.gateway != null }
              ?.gateway
              ?.hostAddress
      return JSONObject()
          .put("network", network())
          .put("ssid", ssid())
          .put("check", gateway?.let { if (it.contains(':')) "[$it]:443" else "$it:443" } ?: "")
          .toString()
    }

    // The certificate is not verified on purpose: the pin of its key is the check.
    override fun pin(check: String): String {
      val net = network ?: return ""
      val raw =
          try {
            net.socketFactory.createSocket()
          } catch (e: Exception) {
            return ""
          }
      // A timeout on the socket holds for each read, so a server that sends a byte now and then
      // could keep the check going. The deadline covers all of it, and closing the socket ends it.
      val answer = checks.submit(Callable { pinThrough(net, raw, check) })
      return try {
        answer.get(CHECK_DEADLINE_MS, TimeUnit.MILLISECONDS)
      } catch (e: Exception) {
        ""
      } finally {
        raw.close()
        answer.cancel(true)
      }
    }

    private fun pinThrough(net: Network, raw: Socket, check: String): String {
      val colon = check.lastIndexOf(':')
      val host = check.substring(0, colon).removePrefix("[").removeSuffix("]")
      val port = check.substring(colon + 1).toInt()
      val address = net.getByName(host)
      raw.soTimeout = CHECK_TIMEOUT_MS.toInt()
      raw.connect(InetSocketAddress(address, port), CHECK_TIMEOUT_MS.toInt())
      val tls = SSLContext.getInstance("TLS").apply { init(null, arrayOf(AnyKey), null) }
      return (tls.socketFactory.createSocket(raw, host, port, false) as SSLSocket).use { socket ->
        socket.startHandshake()
        val key = socket.session.peerCertificates.first().publicKey.encoded
        val sum = MessageDigest.getInstance("SHA-256").digest(key)
        "sha256//" + Base64.encodeToString(sum, Base64.NO_WRAP)
      }
    }

    private fun underlying(): Network? {
      NetworkChangeCallback.cachedDefaultNetwork?.let {
        return it
      }
      @Suppress("DEPRECATION")
      val networks =
          connectivity.allNetworks.filter { network ->
            connectivity.getNetworkCapabilities(network)?.let {
              it.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
                  it.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            } ?: false
          }
      return networks.firstOrNull { network ->
        connectivity
            .getNetworkCapabilities(network)
            ?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == false
      } ?: networks.firstOrNull()
    }
  }

  @SuppressLint("CustomX509TrustManager", "TrustAllX509TrustManager")
  private object AnyKey : X509TrustManager {
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {}

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {}

    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
  }
}

/** Woken by Android when a network becomes available while paused. */
class TrustedNetworkReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent?) {
    val result = goAsync()
    Thread {
      try {
        TrustedNetworks.evaluateNow(context)
      } finally {
        result.finish()
      }
    }
        .start()
  }
}

/** The periodic check while paused; WorkManager keeps it across reboots. */
class TrustedNetworkWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
  override fun doWork(): Result {
    TrustedNetworks.evaluateNow(applicationContext)
    return Result.success()
  }
}
