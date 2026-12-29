// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import com.tailscale.ipn.NetworkChangeCallback
import com.tailscale.ipn.UninitializedApp
import com.tailscale.ipn.mdm.MDMSettings
import java.net.InetAddress
import java.net.InetSocketAddress
import libtailscale.FirewallHost
import org.json.JSONArray
import org.json.JSONObject

internal fun variantFirewallHost(context: Context): FirewallHost? = Host(context)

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
    if (!supported()) return -1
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
