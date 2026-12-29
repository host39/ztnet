// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.Manifest
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.net.VpnService
import android.os.Binder
import android.os.Bundle
import android.os.Process
import com.tailscale.ipn.App
import com.tailscale.ipn.UninitializedApp
import libtailscale.Libtailscale

/**
 * Shared VPN, trusted-network, and backup commands for tests and support. The existing adb
 * authority is guarded by Android's DUMP permission.
 */
open class NetworkProvider : ContentProvider() {
  override fun onCreate(): Boolean = true

  final override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
    val context = context ?: return error("no context")
    if (Binder.getCallingUid() != Process.myUid()) {
      context.enforceCallingPermission(
          Manifest.permission.DUMP,
          "ZTNET network commands require DUMP",
      )
    }
    return try {
      dispatch(context, method, arg)
    } catch (e: Exception) {
      error(e.message ?: e.toString())
    }
  }

  protected open fun dispatch(context: Context, method: String, arg: String?): Bundle {
    return when (method) {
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
        TrustedNetworks.save(context, arg)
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
  }

  private fun tailscale() = App.get().getLibtailscaleApp()

  protected fun result(value: String) = Bundle().apply { putString("result", value) }

  protected fun error(message: String) = Bundle().apply { putString("error", message) }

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
