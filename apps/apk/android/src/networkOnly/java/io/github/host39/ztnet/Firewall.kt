// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.content.Context
import android.net.VpnService
import com.tailscale.ipn.App

/** Bridges the shared Android VPN lifecycle when no firewall is installed. */
@Suppress("UNUSED_PARAMETER")
object Firewall {
  const val supported = false

  fun init(context: Context) {}

  fun enabled() = false

  fun start(context: Context) {}

  fun stop(context: Context) {}

  @JvmStatic fun disconnect(context: Context) = App.get().stopVPN()

  fun setService(vpn: VpnService?) {}

  fun status(): String = """{"supported":false,"on":false,"mode":"off","serviceRunning":false}"""
}
