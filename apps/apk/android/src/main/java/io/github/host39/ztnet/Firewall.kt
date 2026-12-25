// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.VpnService
import android.os.Build
import com.tailscale.ipn.App
import com.tailscale.ipn.IPNService
import com.tailscale.ipn.NetworkChangeCallback
import com.tailscale.ipn.UninitializedApp
import com.tailscale.ipn.mdm.MDMSettings
import com.tailscale.ipn.ui.notifier.Notifier
import com.tailscale.ipn.util.TSLog
import java.io.File
import java.lang.ref.WeakReference
import java.net.InetAddress
import java.net.InetSocketAddress
import libtailscale.Libtailscale
import org.json.JSONArray
import org.json.JSONObject

/**
 * The ZTNET per-app firewall (ADR-003, #33). The filter runs in Go inside the VPN service; this
 * object loads it and answers what it asks Android: who owns a connection, which packages a UID
 * has, and which network is underneath.
 */
object Firewall {
  private const val TAG = "Firewall"

  /** getConnectionOwnerUid needs Android 10. */
  val supported: Boolean
    get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q

  @Volatile private var loaded = false
  @Volatile private var service: WeakReference<VpnService>? = null

  /** Loads the saved rules once per process. Safe to call more than once. */
  @Synchronized
  fun init(context: Context) {
    if (loaded) return
    val app = context.applicationContext
    val dir = File(app.noBackupFilesDir, "firewall")
    dir.mkdirs()
    try {
      Libtailscale.setFirewallHost(Host(app), dir.absolutePath)
    } catch (e: Exception) {
      TSLog.e(TAG, "Loading the firewall rules failed: $e")
    }
    loaded = true
  }

  /** Whether it has something to enforce: Android 10 or later, turned on, and a rule. */
  fun enabled(): Boolean = loaded && Libtailscale.firewallEnabled()

  /** Runs the VPN service for the firewall, without touching the connection to the network. */
  fun start(context: Context) {
    context.startForegroundService(
        Intent(context, IPNService::class.java).setAction(IPNService.ACTION_START_FIREWALL)
    )
  }

  /** Stops a VPN service that only the firewall used. */
  fun stop(context: Context) {
    if (service?.get() == null || Notifier.prefs.value?.WantRunning == true) return
    context.startService(
        Intent(context, IPNService::class.java)
            .setAction(IPNService.ACTION_STOP_VPN)
            .putExtra(TrustedNetworks.EXTRA_PAUSE, true)
    )
  }

  /**
   * Disconnect as other apps and automation ask for it (`DISCONNECT_VPN`): while the firewall is on
   * only the tunnel stops, so no other app can lift the rules.
   */
  @JvmStatic
  fun disconnect(context: Context) {
    val app = App.get()
    init(context)
    if (enabled()) {
      TrustedNetworks.onMemberSwitch(context, false)
      app.setWantRunning(false)
    } else {
      app.stopVPN()
    }
  }

  fun setService(vpn: VpnService?) {
    service = vpn?.let { WeakReference(it) }
  }

  /**
   * The firewall's state as JSON, with Always-on VPN and its lockdown, which the member has to turn
   * on in system settings for the firewall to stay closed while the service is down.
   */
  fun status(): String {
    val status = JSONObject(Libtailscale.firewallStatus())
    val vpn = service?.get()
    status.put("serviceRunning", vpn != null)
    if (vpn != null && supported) {
      status.put("isAlwaysOn", vpn.isAlwaysOn)
      status.put("isLockdownEnabled", vpn.isLockdownEnabled)
    }
    return status.toString()
  }

  private class Host(private val context: Context) : libtailscale.FirewallHost {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)

    override fun supported(): Boolean = Firewall.supported

    override fun connectionOwnerUID(
        protocol: Int,
        localIP: String,
        localPort: Int,
        remoteIP: String,
        remotePort: Int,
    ): Int {
      if (!supported) return -1
      return try {
        connectivity.getConnectionOwnerUid(
            protocol,
            InetSocketAddress(InetAddress.getByName(localIP), localPort),
            InetSocketAddress(InetAddress.getByName(remoteIP), remotePort),
        )
      } catch (e: Exception) {
        // SecurityException while this app is not the active VPN.
        -1
      }
    }

    override fun packagesForUID(uid: Int): String =
        context.packageManager.getPackagesForUid(uid)?.joinToString("\n") ?: ""

    override fun networkType(): String {
      val network = NetworkChangeCallback.cachedDefaultNetwork ?: return "other"
      val capabilities = connectivity.getNetworkCapabilities(network) ?: return "other"
      return when {
        capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
        capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "mobile"
        else -> "other"
      }
    }

    override fun splitTunnelJSON(): String {
      val app = UninitializedApp.get()
      val mdmAllowed = packages(MDMSettings.includedPackages.flow.value.value)
      val mdmDisallowed = packages(MDMSettings.excludedPackages.flow.value.value)
      val (list, allow) =
          when {
            mdmAllowed.isNotEmpty() -> mdmAllowed to true
            mdmDisallowed.isNotEmpty() -> mdmDisallowed to false
            else -> app.selectedPackageNames() to app.allowSelectedPackages()
          }
      val skipping =
          if (allow) {
            list
          } else {
            (list + app.builtInDisallowedPackageNames).distinct()
          }
      return JSONObject()
          .put("allow", allow && list.isNotEmpty())
          .put("packages", JSONArray(skipping))
          .toString()
    }

    private fun packages(value: String?): List<String> =
        value?.split(",")?.map { it.trim() }?.filter { it.isNotEmpty() } ?: emptyList()
  }
}
