// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import io.github.atb00ker.firewall.AccessMode
import io.github.atb00ker.firewall.AppRule as PalladiumRule
import io.github.atb00ker.firewall.BlockedAttempt
import io.github.atb00ker.firewall.FirewallActions
import io.github.atb00ker.firewall.FirewallScreens
import io.github.atb00ker.firewall.FirewallState as PalladiumState
import io.github.atb00ker.firewall.InstalledApp
import io.github.atb00ker.firewall.VpnState

@Composable
internal fun VariantFirewall(state: MemberState, actions: MemberActions) {
  val firewall = state.firewall
  if (!firewall.supported) return
  val shared =
      PalladiumState(
          apps = firewall.apps.map { InstalledApp(it.id, it.name, it.system) },
          rules =
              firewall.rules.map { rule ->
                PalladiumRule(
                    rule.app,
                    when (rule.mode) {
                      "block" -> AccessMode.Block
                      "limit" -> AccessMode.Limit
                      else -> AccessMode.Allow
                    },
                    rule.sites,
                    rule.networks?.wifi ?: true,
                    rule.networks?.mobile ?: true,
                    rule.skipExit,
                )
              },
          attempts =
              firewall.attempts.map {
                BlockedAttempt(it.app, it.destination, it.domain, it.reason, it.count, it.last)
              },
          vpn =
              when {
                state.vpnRevoked -> VpnState.Revoked
                firewall.active -> VpnState.Active
                firewall.vpnError.isNotEmpty() || firewall.error.isNotEmpty() -> VpnState.Failed
                else -> VpnState.Off
              },
          alwaysOn = firewall.alwaysOn == true,
          lockdown = firewall.lockdown == true,
          error = firewall.error.ifEmpty { firewall.vpnError }.ifEmpty { null },
          damaged = firewall.damaged,
          supportsExit = true,
      )
  val scheme =
      if (Look.colors.dark) darkColorScheme(primary = Look.colors.accent)
      else lightColorScheme(primary = Look.colors.accent)
  MaterialTheme(colorScheme = scheme) {
    FirewallScreens(
        shared,
        object : FirewallActions {
          override fun startVpn() = actions.setFirewall(true)

          override fun stopVpn() = actions.setFirewall(false)

          override fun openVpnSettings() = actions.openVpnSettings()

          override fun removeRule(app: String) = actions.saveFirewallRule(app, null)

          override fun saveRule(rule: PalladiumRule): Boolean {
            val mode =
                when (rule.mode) {
                  AccessMode.Allow -> "allow"
                  AccessMode.Block -> "block"
                  AccessMode.Limit -> "limit"
                }
            val networks = Networks(rule.wifi, rule.mobile).takeUnless { it.wifi && it.mobile }
            return actions.saveFirewallRule(
                rule.app,
                AppRule(rule.app, mode, rule.sites, networks, rule.skipExit),
            )
          }

          override fun exportRules() = actions.exportFirewallRules()

          override fun importRules() = actions.importFirewallRules()
        },
    )
  }
}
