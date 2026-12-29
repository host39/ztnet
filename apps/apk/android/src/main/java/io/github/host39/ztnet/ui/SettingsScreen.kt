// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.tailscale.ipn.BuildConfig

@Composable
fun SettingsScreen(state: MemberState, nav: Navigator, actions: MemberActions) {
  Column(Modifier.fillMaxSize()) {
    BackBar("Settings", nav::back)
    Page {
      if (state.joined || state.firewall.supported) {
        Group("Network") {
          Rows(
              if (!state.joined) null
              else {
                {
                  SwitchRow(
                      "Network DNS",
                      state.dnsNote,
                      state.useDns,
                      onChange = actions::setUseDns,
                  )
                }
              },
              if (!state.joined) null
              else {
                {
                  SwitchRow(
                      "Local Network Access",
                      "Reach devices on this Wi-Fi while an exit is in use",
                      state.lanAccess,
                      onChange = actions::setLanAccess,
                  )
                }
              },
              {
                Item(
                    "Always-On VPN",
                    if (state.firewall.alwaysOn == true) "On in Android's settings"
                    else "Android system setting",
                    onClick = actions::openVpnSettings,
                ) {
                  Glyph(Glyphs.Forward, Look.colors.muted, Modifier.size(16.dp))
                }
              },
          )
        }
      }
      Group("Appearance") {
        Card {
          Column(
              Modifier.padding(14.dp),
              verticalArrangement = Arrangement.spacedBy(10.dp),
          ) {
            Words("Accent Colour", Look.label)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
              accents.forEachIndexed { index, (name, light, bright) ->
                val on = index == state.accent
                Box(
                    Modifier.size(40.dp)
                        .clip(CircleShape)
                        .selectable(on, role = Role.RadioButton) { actions.setAccent(index) }
                        .semantics { contentDescription = name }
                        .then(
                            if (on) Modifier.border(2.5.dp, Look.colors.text, CircleShape)
                            else Modifier
                        )
                        .padding(4.dp)
                        .clip(CircleShape)
                        .background(if (Look.colors.dark) bright else light)
                )
              }
            }
          }
          Line()
          Column(
              Modifier.padding(14.dp),
              verticalArrangement = Arrangement.spacedBy(10.dp),
          ) {
            Words("Theme", Look.label)
            Segments(ThemeChoice.entries.map { it.name }, state.theme.ordinal) {
              actions.setTheme(ThemeChoice.entries[it])
            }
          }
        }
      }
      if (!BuildConfig.HAS_FIREWALL) {
        Group("Split Tunnelling") {
          Note("An Excluded App Also Loses Access To The Private Network.", Glyphs.Help)
        }
      }
      Group("Optional Parts") {
        Rows({
          SwitchRow(
              "Hide Hints",
              "Hide Prompts About Adding Optional Parts",
              state.hideHints,
              onChange = actions::setHideHints,
          )
        })
        if (!state.hideHints) {
          Note(
              "Headquarter Enrollment Is Planned For ZTNET With Headquarter And ZTNET Full.",
              Glyphs.Help,
          )
          if (!BuildConfig.HAS_FIREWALL) {
            Note("The Firewall Is Included In ZTNET Full.", Glyphs.Help)
          }
          Note("The Dedicated Proton Picker Is Planned For ZTNET Full.", Glyphs.Help)
        }
      }
      Group("Backup") {
        Rows(
            {
              Item(
                  "Back Up",
                  if (BuildConfig.HAS_FIREWALL)
                      "Rules, trusted networks and network settings in one file"
                  else "Trusted networks and network settings in one file",
              ) {
                Press("Back Up", actions::backUp)
              }
            },
            {
              Item("Restore", "Shows the changes first") {
                Press("Choose File", actions::pickBackup)
              }
            },
        )
      }
      Group("Account") {
        Rows(
            if (!state.joined) null
            else {
              {
                Item(
                    "Server",
                    if (state.selfHosted) "${state.server} · Headscale" else "Hosted Tailscale",
                )
              }
            },
            if (!state.joined) null
            else {
              {
                Item("Device Name", state.device, onClick = { nav.over = Over.Rename }) {
                  Glyph(Glyphs.Forward, Look.colors.muted, Modifier.size(16.dp))
                }
              }
            },
            {
              Item(
                  "More Settings",
                  "About, licenses and settings of the Tailscale app ZTNET is built on",
                  onClick = actions::openMoreSettings,
              ) {
                Glyph(Glyphs.Forward, Look.colors.muted, Modifier.size(16.dp))
              }
            },
            if (!state.joined) null
            else {
              {
                Item(
                    "Leave ${state.network.ifEmpty { "Network" }}",
                    "You need a new token to join again",
                ) {
                  Press("Leave", { nav.over = Over.Leave }, kind = Kind.Danger)
                }
              }
            },
        )
      }
    }
  }
}

@Composable
private fun Group(title: String, content: @Composable () -> Unit) {
  Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
    Words(title, Look.note)
    content()
  }
}

@Composable
fun RenameSheet(state: MemberState, actions: MemberActions, onClose: () -> Unit) {
  var name by remember { mutableStateOf(state.device) }
  val host = hostName(name)
  val save = {
    if (host.isNotEmpty()) {
      actions.rename(host)
      onClose()
    }
  }
  Sheet("Device Name", onClose) {
    Field("Name", name, { name = it }, action = ImeAction.Done, onDone = save)
    Words(
        if (host.isEmpty()) "Use letters or digits" else "Your administrator sees it as $host",
        Look.note,
    )
    Press(
        "Save",
        save,
        Modifier.fillMaxWidth(),
        Kind.Primary,
        enabled = host.isNotEmpty(),
        large = true,
    )
  }
}

@Composable
fun LeaveSheet(state: MemberState, actions: MemberActions, onClose: () -> Unit) {
  Sheet("Leave ${state.networkLabel}?", onClose) {
    Words(
        "This phone signs out and disconnects. You need a new token from your administrator to join again. Your firewall rules and trusted networks stay.",
        color = Look.colors.muted,
    )
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
      Press("Cancel", onClose, Modifier.weight(1f), large = true)
      Press(
          "Leave",
          {
            actions.leave()
            onClose()
          },
          Modifier.weight(1f),
          Kind.Danger,
          large = true,
      )
    }
  }
}

@Composable
fun RestoreSheet(over: Over.Restore, actions: MemberActions, onClose: () -> Unit) {
  val preview = over.preview
  val differences = preview.differences
  Sheet("Restore This Backup?", onClose) {
    if (preview.backup.created.isNotEmpty()) {
      Words("Made ${preview.backup.created.take(10)}", Look.note)
    }
    if (differences.isEmpty()) {
      Words("This phone already has everything in this backup.")
    } else {
      Words(
          "It replaces the settings below. If a step fails, everything stays as it is.",
          Look.note,
      )
      Column {
        for (difference in differences) {
          Line()
          Column(Modifier.padding(vertical = 9.dp)) {
            Words(difference.what, Look.label)
            Words("From ${difference.from} to ${difference.to}", Look.note)
          }
        }
        Line()
      }
    }
    for (skipped in preview.skipped) Note("Skipped: $skipped", Glyphs.Alert, Look.colors.warning)
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
      Press("Cancel", onClose, Modifier.weight(1f), large = true)
      Press(
          "Restore",
          {
            actions.restore(over.file)
            onClose()
          },
          Modifier.weight(1f),
          Kind.Primary,
          enabled = differences.isNotEmpty(),
          large = true,
      )
    }
  }
}
