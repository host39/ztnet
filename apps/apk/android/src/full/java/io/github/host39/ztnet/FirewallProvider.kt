// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.content.Context
import android.os.Bundle
import libtailscale.Libtailscale

/** Adds firewall commands to the shared adb control path in ZTNET Full. */
class FirewallProvider : NetworkProvider() {
  override fun dispatch(context: Context, method: String, arg: String?): Bundle {
    Firewall.init(context)
    return when (method) {
      "status" -> result(Firewall.status())
      "rules" -> result(Libtailscale.firewallRules())
      "set-rules" -> {
        if (arg.isNullOrBlank()) return error("set-rules needs the rule document as its argument")
        if (!Firewall.supported) return error("the firewall needs Android 10 or later")
        Libtailscale.firewallSetRules(arg)
        result(Libtailscale.firewallRules())
      }
      "activity" -> result(Libtailscale.firewallActivity())
      else -> super.dispatch(context, method, arg)
    }
  }
}
