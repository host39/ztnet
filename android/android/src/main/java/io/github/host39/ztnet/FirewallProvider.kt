// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: BSD-3-Clause
package io.github.host39.ztnet

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.net.VpnService
import android.os.Bundle
import com.tailscale.ipn.App
import com.tailscale.ipn.UninitializedApp
import libtailscale.Libtailscale

/**
 * The firewall's control path until the screens exist (#10): `adb shell content call`. The manifest
 * guards it with the DUMP permission, which only the shell and the system hold.
 *
 * Methods: `status`, `rules`, `set-rules` (the rule document as the argument), `activity`,
 * `start-vpn` and `stop-vpn`. Trusted networks (#13) until their screens exist: `trusted`,
 * `set-trusted` (`{"enabled","home","networks"}` as the argument), `trusted-here` (the current
 * Wi-Fi name and gateway) and `trusted-pin` (a host:port, the router check on the current network).
 * Backup and restore (#52) until their screens exist: `backup`, `restore-preview` and `restore`,
 * both with the backup as the argument. The result is under `result`, or an error under `error`.
 */
class FirewallProvider : ContentProvider() {
  override fun onCreate(): Boolean = true

  override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
    val context = context ?: return error("no context")
    Firewall.init(context)
    return try {
      when (method) {
        "status" -> result(Firewall.status())
        "rules" -> result(Libtailscale.firewallRules())
        "set-rules" -> {
          if (arg.isNullOrBlank()) return error("set-rules needs the rule document as its argument")
          if (!Firewall.supported) return error("the firewall needs Android 10 or later")
          Libtailscale.firewallSetRules(arg)
          result(Libtailscale.firewallRules())
        }
        "activity" -> result(Libtailscale.firewallActivity())
        "start-vpn" -> {
          if (VpnService.prepare(context) != null) {
            return error(
                "VPN consent is missing: open ZTNET once, or run `appops set ${context.packageName} ACTIVATE_VPN allow`"
            )
          }
          App.get()
          UninitializedApp.get().startVPN()
          result("starting")
        }
        "trusted" -> result(Libtailscale.trustedStatus(TrustedNetworks.dir(context)))
        "set-trusted" -> {
          if (arg.isNullOrBlank()) return error("set-trusted needs the list as its argument")
          Libtailscale.trustedSetConfig(TrustedNetworks.dir(context), arg)
          TrustedNetworks.evaluateSoon(context)
          result(Libtailscale.trustedStatus(TrustedNetworks.dir(context)))
        }
        "trusted-here" -> result(TrustedNetworks.here(context))
        "trusted-pin" -> {
          if (arg.isNullOrBlank()) return error("trusted-pin needs a host:port")
          result(TrustedNetworks.pin(context, arg))
        }
        "backup" -> result(Libtailscale.backupCreate(tailscale(), TrustedNetworks.dir(context)))
        "restore-preview" -> {
          if (arg.isNullOrBlank()) return error("restore-preview needs the backup as its argument")
          result(Libtailscale.backupPreview(tailscale(), TrustedNetworks.dir(context), arg))
        }
        "restore" -> {
          if (arg.isNullOrBlank()) return error("restore needs the backup as its argument")
          val restored = Libtailscale.backupRestore(tailscale(), TrustedNetworks.dir(context), arg)
          TrustedNetworks.evaluateSoon(context)
          result(restored)
        }
        "stop-vpn" -> {
          UninitializedApp.get().stopVPN()
          result("stopping")
        }
        else -> error("unknown method $method")
      }
    } catch (e: Exception) {
      error(e.message ?: e.toString())
    }
  }

  private fun tailscale() = App.get().getLibtailscaleApp()

  private fun result(value: String) = Bundle().apply { putString("result", value) }

  private fun error(message: String) = Bundle().apply { putString("error", message) }

  override fun query(
      uri: Uri,
      projection: Array<out String>?,
      selection: String?,
      selectionArgs: Array<out String>?,
      sortOrder: String?,
  ): Cursor? = null

  override fun getType(uri: Uri): String? = null

  override fun insert(uri: Uri, values: ContentValues?): Uri? = null

  override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0

  override fun update(
      uri: Uri,
      values: ContentValues?,
      selection: String?,
      selectionArgs: Array<out String>?,
  ): Int = 0
}
