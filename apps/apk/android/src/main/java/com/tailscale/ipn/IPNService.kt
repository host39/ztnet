// Copyright (c) Tailscale Inc & AUTHORS
// SPDX-License-Identifier: BSD-3-Clause
package com.tailscale.ipn

import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Network
import android.net.VpnService
import android.os.Build
import android.system.OsConstants
import com.tailscale.ipn.mdm.MDMSettings
import com.tailscale.ipn.ui.model.Ipn
import com.tailscale.ipn.ui.notifier.Notifier
import com.tailscale.ipn.util.TSLog
import io.github.host39.ztnet.Firewall
import io.github.host39.ztnet.TrustedNetworks
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import libtailscale.Libtailscale

open class IPNService : VpnService(), libtailscale.IPNService {
  private val TAG = "IPNService"
  private val randomID: String = UUID.randomUUID().toString()
  private lateinit var app: App
  val scope = CoroutineScope(Dispatchers.IO)
  private var closed = false

  override fun id(): String {
    return randomID
  }

  override fun updateVpnStatus(status: Boolean) {
    if (status && prepare(this) == null) {
      if (Firewall.wasRevoked(this)) Firewall.recordRevoked(this, false)
      _vpnPermissionRevoked.value = false
    }
    app.getAppScopedViewModel().setVpnActive(status)
  }

  override fun onCreate() {
    super.onCreate()
    // grab app to make sure it initializes
    app = App.get()
    // ZTNET firewall: load the rules and let status read Always-on and lockdown.
    Firewall.init(this)
    Firewall.setService(this)

    NetworkChangeCallback.setUnderlyingNetworkListener { network ->
      updateUnderlyingNetwork(network)
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int =
      when (intent?.action) {
        ACTION_STOP_VPN -> {
          // ZTNET trusted networks: a stop that is not a pause is the member's switch.
          if (intent?.getBooleanExtra(TrustedNetworks.EXTRA_PAUSE, false) != true) {
            TrustedNetworks.onMemberSwitch(this, false)
          }
          app.setWantRunning(false)
          close()
          START_NOT_STICKY
        }
        ACTION_RESTART_VPN -> {
          if (Firewall.enabled()) {
            // ZTNET firewall: the VPN holds every app, so only the list is read again. Building
            // it anew would leave a moment in which nothing filters.
            Libtailscale.firewallRefresh()
          } else if (!TrustedNetworks.staysOff(this)) {
            // ZTNET trusted networks: a restart does not turn on what is off or paused.
            app.setWantRunning(false) {
              close()
              app.resumeVPN() // ZTNET: not the member's own start
            }
          } else {
            close()
          }
          START_NOT_STICKY
        }
        ACTION_START_FOREGROUND_ONLY -> {
          // Start the foreground service notification without creating a VPN tunnel.
          // This is used during interactive login so that Android does not freeze the process
          // or restrict network access while the user completes auth in the browser.
          showForegroundNotification()
          START_NOT_STICKY
        }
        ACTION_START_VPN -> {
          closed = false // ZTNET: a start can reach a closed instance before Android ends it.
          showForegroundNotification()
          TrustedNetworks.onMemberSwitch(this, true) // ZTNET trusted networks
          app.setWantRunning(true)
          Libtailscale.requestVPN(this)
          START_STICKY
        }
        // ZTNET trusted networks: the start after a pause. ZTNET may have been turned off, or
        // come home again, since that was decided, and only the member turns it on.
        ACTION_RESUME_VPN -> {
          closed = false
          showForegroundNotification()
          val off = TrustedNetworks.staysOff(this)
          if (!off) app.setWantRunning(true)
          if (!off || Firewall.enabled()) {
            Libtailscale.requestVPN(this)
            START_STICKY
          } else {
            close()
            START_NOT_STICKY
          }
        }
        // ZTNET firewall: the VPN service without a change to WantRunning.
        ACTION_START_FIREWALL -> {
          closed = false
          showForegroundNotification()
          Libtailscale.requestVPN(this)
          START_STICKY
        }
        "android.net.VpnService" -> {
          // This means we were started by Android due to Always On VPN.
          // We show a non-foreground notification because we weren't
          // started as a foreground service.
          scope.launch {
            // Collect the first value of hideDisconnectAction asynchronously.
            val hideDisconnectAction = MDMSettings.forceEnabled.flow.first()
            val exitNodeName =
                UninitializedApp.getExitNodeName(Notifier.prefs.value, Notifier.netmap.value)
            app.notifyStatus(true, hideDisconnectAction.value, exitNodeName)
          }
          // ZTNET trusted networks: only the member turns ZTNET on; the firewall runs either way.
          if (!TrustedNetworks.staysOff(this)) app.setWantRunning(true)
          Libtailscale.requestVPN(this)
          START_STICKY
        }
        else -> {
          // This means that we were restarted after the service was killed
          // (potentially due to OOM).
          // ZTNET firewall: it also runs without a network to connect to.
          if (UninitializedApp.get().isAbleToStartVPN() || Firewall.enabled()) {
            showForegroundNotification()
            App.get()
            Libtailscale.requestVPN(this)
            START_STICKY
          } else {
            START_NOT_STICKY
          }
        }
      }

  override fun close() {
    if (closed) return
    closed = true
    Notifier.setState(Ipn.State.Stopping)
    disconnectVPN()
    Libtailscale.serviceDisconnect(this)
  }

  override fun disconnectVPN() {
    stopSelf()
  }

  override fun onDestroy() {
    NetworkChangeCallback.setUnderlyingNetworkListener(null)
    Firewall.setService(null)
    close()
    updateVpnStatus(false)
    super.onDestroy()
  }

  override fun onRevoke() {
    Firewall.recordRevoked(this, true)
    _vpnPermissionRevoked.value = true
    // VPN permission was granted to another app, so tell the Go backend and then set prepared to be
    // false so that when user attempts to connect again, VpnService.prepare() is called
    app.setWantRunning(false)
    setVpnPrepared(false)
    close()
    updateVpnStatus(false)
    super.onRevoke()
  }

  private fun setVpnPrepared(isPrepared: Boolean) {
    app.getAppScopedViewModel().setVpnPrepared(isPrepared)
  }

  private fun updateUnderlyingNetwork(network: Network?) {
    val networks = network?.let { arrayOf(it) } ?: emptyArray()
    if (!setUnderlyingNetworks(networks)) {
      TSLog.w(TAG, "Failed to set underlying network: $network")
    } else {
      TSLog.d(TAG, "Set underlying network: $network")
    }
  }

  private fun showForegroundNotification(
      hideDisconnectAction: Boolean,
      exitNodeName: String? = null,
  ) {
    try {
      startForeground(
          UninitializedApp.STATUS_NOTIFICATION_ID,
          UninitializedApp.get().buildStatusNotification(true, hideDisconnectAction, exitNodeName),
      )
    } catch (e: Exception) {
      TSLog.e(TAG, "Failed to start foreground service: $e")
    }
  }

  private fun showForegroundNotification() {
    val hideDisconnectAction = MDMSettings.forceEnabled.flow.value.value
    val exitNodeName = UninitializedApp.getExitNodeName(Notifier.prefs.value, Notifier.netmap.value)
    showForegroundNotification(hideDisconnectAction, exitNodeName)
  }

  private fun configIntent(): PendingIntent {
    return PendingIntent.getActivity(
        this,
        0,
        Intent(this, MainActivity::class.java),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
  }

  private fun allowApp(b: Builder, name: String) {
    try {
      b.addAllowedApplication(name)
    } catch (e: PackageManager.NameNotFoundException) {
      TSLog.e(TAG, "Failed to add allowed application: $e")
    }
  }

  private fun disallowApp(b: Builder, name: String) {
    try {
      b.addDisallowedApplication(name)
    } catch (e: PackageManager.NameNotFoundException) {
      TSLog.e(TAG, "Failed to add disallowed application: $e")
    }
  }

  override fun newBuilder(): VPNServiceBuilder {
    val b: Builder =
        Builder()
            .setConfigureIntent(configIntent())
            .allowFamily(OsConstants.AF_INET)
            .allowFamily(OsConstants.AF_INET6)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      b.setMetered(false) // Inherit the metered status from the underlying networks.
    }

    val underlyingNetwork = NetworkChangeCallback.cachedDefaultNetwork
    b.setUnderlyingNetworks(underlyingNetwork?.let { arrayOf(it) } ?: emptyArray())

    if (Firewall.enabled()) {
      // ZTNET firewall: every app but ZTNET passes the filter; the lists below mean Skip Exit
      // Node instead (ADR-003).
      disallowApp(b, UninitializedApp.get().packageName)
      return VPNServiceBuilder(b)
    }

    val mdmAllowed =
        MDMSettings.includedPackages.flow.value.value?.split(",")?.map { it.trim() } ?: emptyList()
    val mdmDisallowed =
        MDMSettings.excludedPackages.flow.value.value?.split(",")?.map { it.trim() } ?: emptyList()

    var packagesList: List<String>
    var allowPackages: Boolean
    if (mdmAllowed.isNotEmpty()) {
      // An admin defined a list of packages that are exclusively allowed to be used via
      // Tailscale, so only allow those.
      packagesList = mdmAllowed
      allowPackages = true
      TSLog.d(TAG, "Included application packages were set via MDM: $mdmAllowed")
    } else if (mdmDisallowed.isNotEmpty()) {
      // An admin defined a list of packages that are excluded from accessing Tailscale,
      // so ignore user definitions and only exclude those
      packagesList = mdmDisallowed
      allowPackages = false
      TSLog.d(TAG, "Excluded application packages were set via MDM: $mdmDisallowed")
    } else {
      // Otherwise, prevent user manually disallowed apps from getting their traffic + DNS routed
      // via Tailscale
      packagesList = UninitializedApp.get().selectedPackageNames()
      allowPackages = UninitializedApp.get().allowSelectedPackages()
      TSLog.d(TAG, "Application packages were set by user: $packagesList")
    }

    packagesList =
        packagesForVpnBuilder(
            packagesList = packagesList,
            allowPackages = allowPackages,
            tailscalePackageName = UninitializedApp.get().packageName,
            builtInDisallowedPackages = UninitializedApp.get().builtInDisallowedPackageNames,
        )

    if (allowPackages) {
      for (packageName in packagesList) {
        TSLog.d(TAG, "Including app: $packageName")
        allowApp(b, packageName)
      }
    } else {
      for (packageName in packagesList) {
        TSLog.d(TAG, "Disallowing app: $packageName")
        disallowApp(b, packageName)
      }
    }

    return VPNServiceBuilder(b)
  }

  companion object {
    // Until the service reports a change, use the persisted state from the previous process.
    private val _vpnPermissionRevoked = MutableStateFlow<Boolean?>(null)
    val vpnPermissionRevoked = _vpnPermissionRevoked.asStateFlow()

    const val ACTION_START_VPN = "com.tailscale.ipn.START_VPN"
    const val ACTION_RESUME_VPN = "io.github.host39.ztnet.RESUME_VPN"
    const val ACTION_START_FIREWALL = "io.github.host39.ztnet.START_FIREWALL"
    const val ACTION_STOP_VPN = "com.tailscale.ipn.STOP_VPN"
    const val ACTION_RESTART_VPN = "com.tailscale.ipn.RESTART_VPN"
    const val ACTION_START_FOREGROUND_ONLY = "com.tailscale.ipn.START_FOREGROUND_ONLY"
  }
}

internal fun packagesForVpnBuilder(
    packagesList: List<String>,
    allowPackages: Boolean,
    tailscalePackageName: String,
    builtInDisallowedPackages: List<String>,
): List<String> =
    if (allowPackages) {
      if (packagesList.isEmpty()) {
        emptyList()
      } else {
        (packagesList + tailscalePackageName).distinct()
      }
    } else {
      (packagesList + builtInDisallowedPackages).distinct()
    }
