// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun JoinScreen(
    state: MemberState,
    actions: MemberActions,
    onBack: (() -> Unit)?,
    openSettings: (() -> Unit)? = null,
) {
  var hosted by remember { mutableStateOf(!state.selfHosted) }
  var server by remember { mutableStateOf("") }
  var token by remember { mutableStateOf("") }
  var device by remember { mutableStateOf(state.device) }
  var problem by remember { mutableStateOf("") }
  fun join(token: String) {
    val url = if (hosted) null else serverUrl(server)
    problem =
        when {
          !hosted && url == null -> "Enter the server address your administrator gave you"
          hostName(device).isEmpty() -> "Enter a name with letters or digits for this phone"
          else -> ""
        }
    if (problem.isEmpty()) actions.join(url, token.trim(), hostName(device))
  }
  Column(Modifier.fillMaxSize()) {
    if (onBack != null) BackBar("", onBack)
    if (openSettings != null) {
      Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        TextLink("Settings", openSettings)
      }
    }
    Page {
      Column(
          Modifier.fillMaxWidth().padding(top = if (onBack == null) 28.dp else 0.dp),
          horizontalAlignment = Alignment.CenterHorizontally,
          verticalArrangement = Arrangement.spacedBy(8.dp),
      ) {
        Mark(Modifier.size(56.dp))
        Spacer(Modifier.height(2.dp))
        Title("Join A Network", style = Look.heading.copy(fontSize = 25.sp, lineHeight = 31.sp))
        Words(
            "Use the server address and token from your administrator",
            Look.note,
            align = TextAlign.Center,
        )
      }
      Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Words("Server Type", Look.label.copy(fontSize = 13.sp))
        Segments(listOf("Self-Hosted", "Hosted Tailscale"), if (hosted) 1 else 0) {
          hosted = it == 1
          problem = ""
        }
      }
      if (!hosted) {
        Field("Server Address", server, { server = it }, type = KeyboardType.Uri)
        if (serverUrl(server)?.let(::unencrypted) == true) {
          Words(
              "This address is not encrypted. Somebody on the way can pose as the server and take " +
                  "the token.",
              Look.note,
              color = Look.colors.danger,
          )
        }
      }
      Field("Invite Token", token, { token = it }, mono = true, secret = true)
      Field("Device Name", device, { device = it }, action = ImeAction.Done)
      if (problem.isNotEmpty()) Words(problem, Look.note, color = Look.colors.danger)
      Press(
          if (state.joining) "Joining" else "Join Network",
          { join(token) },
          Modifier.fillMaxWidth().padding(top = 6.dp),
          Kind.Primary,
          enabled = token.isNotBlank() && !state.joining,
          large = true,
      )
      Press(
          "Sign In With The Browser Instead",
          { join("") },
          Modifier.fillMaxWidth(),
          enabled = !state.joining,
          large = true,
      )
      if (onBack == null && state.firewall.supported) {
        TextLink("Use Only The Firewall", actions::useOnlyFirewall, Modifier.fillMaxWidth())
      }
    }
  }
}

@Composable
fun WaitingScreen(state: MemberState, actions: MemberActions, now: Now) {
  Page {
    Column(
        Modifier.fillMaxWidth().padding(top = 60.dp, bottom = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
      Tile(64.dp, Look.colors.accentTint) {
        Glyph(Glyphs.Clock, Look.colors.accentText, Modifier.size(32.dp))
      }
      Title("Waiting For Approval", style = Look.heading.copy(fontSize = 25.sp, lineHeight = 31.sp))
      Words(
          "Your administrator needs to approve this phone. ZTNET connects by itself once they do.",
          Look.body,
          Modifier.padding(horizontal = 24.dp),
          Look.colors.muted,
          TextAlign.Center,
      )
    }
    Rows(
        { Item("Server", state.server) },
        { Item("Device", "${state.device} · Android") },
        {
          Item(
              "Requested",
              if (state.requestedAt > 0) now.clock(state.requestedAt) else "Now",
          ) {
            Pill("Pending", Tone.Accent, Glyphs.Clock)
          }
        },
    )
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
      Press("Cancel Request", actions::cancelRequest, Modifier.weight(1f), large = true)
      Press("Check Again", actions::checkAgain, Modifier.weight(1f), Kind.Primary, large = true)
    }
  }
}
