// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.ui.graphics.ImageBitmap

/** What the screens ask of the device. Failures come back as a message on the screen. */
interface MemberActions {
  /** Joins with an invite token, or with an empty one through the browser. */
  fun join(server: String?, token: String, device: String)

  fun useOnlyFirewall()

  fun checkAgain()

  fun cancelRequest()

  fun signInAgain()

  fun leave()

  fun rename(device: String)

  fun connect(on: Boolean)

  fun chooseExit(id: String?)

  fun measureExits()

  fun setLanAccess(on: Boolean)

  fun setUseDns(on: Boolean)

  fun setPauseOnTrusted(on: Boolean)

  fun setExitOnlyAtHome(on: Boolean)

  /** Reads the current network and runs its router check; [check] is another host:port to try. */
  suspend fun here(check: String?): Here

  fun trust(network: TrustedNetwork)

  fun distrust(name: String)

  fun allowNameInBackground()

  fun setFirewall(on: Boolean)

  fun saveFirewallRule(app: String, rule: AppRule?): Boolean

  fun exportFirewallRules()

  fun importFirewallRules()

  suspend fun icon(app: String): ImageBitmap?

  fun openVpnSettings()

  fun openHealth()

  fun openMoreSettings()

  fun setHideHints(hide: Boolean)

  fun setTheme(theme: ThemeChoice)

  fun setAccent(accent: Int)

  fun backUp()

  fun pickBackup()

  fun restore(file: String)

  fun copy(text: String)
}
