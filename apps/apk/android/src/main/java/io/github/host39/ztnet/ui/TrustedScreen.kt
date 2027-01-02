// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp

@Composable
fun TrustedScreen(state: MemberState, nav: Navigator, actions: MemberActions, now: Now) {
  // Networks switched off here stay in sight until the member leaves the page.
  var removed by remember { mutableStateOf(emptyList<TrustedNetwork>()) }
  val trusted = state.trusted
  Column(Modifier.fillMaxSize()) {
    BackBar("Trusted Networks", nav::back)
    Page {
      Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Press("Add Trusted Network", { nav.over = Over.AddTrusted }, glyph = Glyphs.Plus)
        Words(
            "Networks where your home router already reaches the private network, so ZTNET can pause there",
            Look.note,
        )
      }
      if (trusted.damaged) {
        Note(
            "The saved list was damaged. Check it, and change something to save it anew.",
            Glyphs.Lock,
        )
      }
      Rows(
          {
            SwitchRow(
                "Pause At Home",
                trusted.pauseNote,
                trusted.enabled,
                onChange = actions::setPauseOnTrusted,
            )
          },
          {
            Column(
                Modifier.padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
              Words("At Home", Look.label)
              Segments(
                  listOf("Pause Tunnel", "Exit Node Off"),
                  if (trusted.exitOnly) 1 else 0,
                  enabled = trusted.enabled,
              ) {
                actions.setExitOnlyAtHome(it == 1)
              }
              Words(
                  "Exit Node Off keeps the private network tunnel connected.",
                  Look.note,
              )
              if (state.firewall.supported) {
                Words(
                    "When enabled, the local firewall stays on while the tunnel pauses.",
                    Look.note,
                )
              }
              if (hasHeadquarterAgent) {
                Words(
                    "When enrolled, Headquarter keeps reporting while the tunnel pauses if it can reach the hub.",
                    Look.note,
                )
              }
            }
          },
      )
      val names = trusted.networks.map { it.name }
      val listed =
          trusted.networks.map { it to true } +
              removed.filter { it.name !in names }.map { it to false }
      if (listed.isNotEmpty()) {
        Rows(
            *listed
                .map { (network, on) ->
                  @Composable {
                    SwitchRow(
                        network.name,
                        if (on) lastPaused(state, network.name, now) else "Not trusted",
                        on,
                        if (network.ssid.isEmpty()) Glyphs.Lan else Glyphs.Wifi,
                    ) { trust ->
                      if (trust) {
                        actions.trust(network)
                      } else {
                        removed = removed.filter { it.name != network.name } + network
                        actions.distrust(network.name)
                      }
                    }
                  }
                }
                .toTypedArray()
        )
      }
      if (trusted.networks.any { it.ssid.isNotEmpty() } && !state.nameInBackground) {
        Rows({
          Item(
              "Check The Wi-Fi Name Too",
              "Android gives the name in the background only with location allowed all the time. Without it, the router check decides alone.",
          ) {
            Press("Allow", actions::allowNameInBackground)
          }
        })
      }
      Note("If you turn ZTNET off yourself, it stays off here and after you leave.", Glyphs.Lock)
    }
  }
}

private fun lastPaused(state: MemberState, name: String, now: Now): String {
  val last =
      state.changes.firstOrNull {
        it.network == name && (it.kind == Change.PAUSED || it.kind == Change.EXIT_OFF)
      }
  return when {
    state.trusted.paused == name -> "Paused here now"
    last != null -> "Paused ${now.clock(last.at)}"
    else -> "Checked by its router's key"
  }
}

@Composable
fun AddTrustedSheet(state: MemberState, actions: MemberActions, onClose: () -> Unit) {
  var here by remember { mutableStateOf<Here?>(null) }
  var check by remember { mutableStateOf("") }
  var name by remember { mutableStateOf("") }
  var round by remember { mutableIntStateOf(0) }
  LaunchedEffect(round) {
    here = null
    val found = actions.here(check.trim().ifEmpty { null })
    if (check.isBlank()) check = found.check
    if (name.isBlank()) name = found.ssid
    here = found
  }
  val found = here
  val passed = found != null && found.pin.isNotEmpty()
  Sheet("Add Trusted Network", onClose) {
    Row(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(Look.colors.accentTint)
            .border(1.dp, Look.colors.accent.copy(alpha = 0.4f), RoundedCornerShape(10.dp))
            .padding(12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      Glyph(Glyphs.Wifi)
      Column(Modifier.weight(1f)) {
        Words(found?.ssid?.ifEmpty { "This Network" } ?: "This Network", Look.label)
        Words("Connected now", Look.note)
      }
      when {
        found == null -> Pill("Checking Router", Tone.Quiet, Glyphs.Clock)
        passed -> Pill("Router Check Passed", Tone.Good, Glyphs.Check)
        else -> Pill("Router Check Failed", Tone.Danger, Glyphs.Close)
      }
    }
    if (found != null && found.ssid.isEmpty()) {
      Field("Network Name", name, { name = it })
    }
    if (found != null && !passed) {
      Words(found.error, Look.note, color = Look.colors.danger)
      Field("Router Or Server On This Network", check, { check = it }, mono = true)
      Press("Check Again", { round++ }, Modifier.fillMaxWidth(), large = true)
    }
    Words(
        if (found == null || found.ssid.isNotEmpty())
            "Only this Wi-Fi with this router counts. A network that copies the name is not trusted."
        else "Only a network with this router counts, whatever its name.",
        Look.note,
    )
    val taken = state.trusted.networks.any { it.name == name.trim() }
    if (taken)
        Words("${name.trim()} is already trusted. Adding it again renews its check.", Look.note)
    Press(
        "Add Network",
        {
          if (found != null) {
            actions.trust(TrustedNetwork(name.trim(), found.ssid, found.check, found.pin))
          }
          onClose()
        },
        Modifier.fillMaxWidth(),
        Kind.Primary,
        enabled = passed && name.isNotBlank(),
        large = true,
    )
  }
}
