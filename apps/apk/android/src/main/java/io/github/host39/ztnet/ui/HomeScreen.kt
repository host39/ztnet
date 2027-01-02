// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneId

/** The clock the screens show times against. */
data class Now(val at: Instant, val zone: ZoneId) {
  fun clock(seconds: Long): String = clock(seconds, at, zone)

  fun isToday(seconds: Long): Boolean = isToday(seconds, at, zone)
}

@Composable
fun HomeScreen(
    state: MemberState,
    nav: Navigator,
    actions: MemberActions,
    now: Now,
    extras: @Composable () -> Unit,
) {
  Page {
    if (state.keyExpires) {
      Notice(
          "This phone's sign-in expires soon. Sign in again to stay connected.",
          Tone.Warning,
          "Sign In",
          actions::signInAgain,
      )
    }
    if (state.healthWarnings > 0) {
      Notice(
          if (state.healthWarnings == 1) "The network reports a problem"
          else "The network reports ${state.healthWarnings} problems",
          Tone.Warning,
          "Show",
          actions::openHealth,
      )
    }
    extras()
    StatusCard(state, nav, actions, now)
    if (state.joined && state.trusted.networks.isNotEmpty()) PauseCard(state, actions)
    if (state.joined) TrafficCard(state, nav, actions)
    if (state.firewall.supported) FirewallCard(state, nav)
  }
}

@Composable
private fun StatusCard(state: MemberState, nav: Navigator, actions: MemberActions, now: Now) {
  val colors = Look.colors
  // Only the member turns the switch. A pause at home leaves it on.
  val paused = state.link == Link.Paused
  val on = paused || state.link == Link.Connected || state.link == Link.Connecting
  Card {
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
      Row(
          verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(12.dp),
      ) {
        when {
          paused ->
              Tile(48.dp, colors.warningTint) {
                Glyph(Glyphs.Pause, colors.warning, Modifier.size(24.dp))
              }
          else ->
              Tile(48.dp, if (on) colors.goodTint else colors.quietTint) {
                Glyph(Glyphs.Shield, if (on) colors.good else colors.quiet, Modifier.size(24.dp))
              }
        }
        Column(Modifier.weight(1f)) {
          Title(
              when (state.link) {
                Link.Connected -> "Connected"
                Link.Connecting -> "Connecting"
                Link.Paused -> "Paused At Home"
                Link.NotJoined -> "Not Joined"
                else -> "Off"
              }
          )
          Words(state.linkReason(now.at, now.zone), Look.note)
        }
        if (state.joined) {
          Box(
              Modifier.clip(CircleShape)
                  .toggleable(
                      on,
                      !state.switchLocked,
                      Role.Switch,
                      onValueChange = actions::connect,
                  )
                  .semantics { contentDescription = "ZTNET" }
                  .alpha(if (state.switchLocked) 0.5f else 1f)
                  .padding(4.dp)
          ) {
            Knob(on, large = true)
          }
        }
      }
      if (state.joined) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
          Fact("My IPv4", Modifier.weight(1f)) {
            Words(state.ipv4.ifEmpty { "None" }, Look.mono, Modifier.weight(1f))
            if (state.ipv4.isNotEmpty()) {
              GlyphButton(
                  Glyphs.Copy,
                  "Copy My IPv4",
                  { actions.copy(state.ipv4) },
                  Modifier.size(32.dp),
              )
            }
          }
          Fact("Status", Modifier.widthIn(max = 140.dp)) {
            when (state.link) {
              Link.Connected -> Pill("Online", Tone.Good, Glyphs.Check)
              Link.Connecting -> Pill("Connecting", Tone.Accent, Glyphs.Clock)
              Link.Paused -> Pill("Paused", Tone.Warning, Glyphs.Pause)
              else -> Pill("Off", Tone.Quiet)
            }
          }
        }
        if (state.ipv6.isNotEmpty()) {
          Row {
            Fact("My IPv6", Modifier.fillMaxWidth()) {
              Words(state.ipv6, Look.mono, Modifier.weight(1f))
              GlyphButton(
                  Glyphs.Copy,
                  "Copy My IPv6",
                  { actions.copy(state.ipv6) },
                  Modifier.size(32.dp),
              )
            }
          }
        }
      } else {
        Press(
            "Join A Network",
            { nav.open(Place.Join) },
            Modifier.fillMaxWidth(),
            Kind.Primary,
            large = true,
        )
      }
    }
  }
}

@Composable
private fun PauseCard(state: MemberState, actions: MemberActions) {
  Rows({
    SwitchRow(
        "Pause At Home",
        state.trusted.pauseNote,
        state.trusted.enabled,
        Glyphs.Pause,
        onChange = actions::setPauseOnTrusted,
    )
  })
}

@Composable
private fun Fact(label: String, modifier: Modifier, value: @Composable RowScope.() -> Unit) {
  Column(
      modifier
          .clip(RoundedCornerShape(8.dp))
          .background(Look.colors.inset)
          .padding(horizontal = 11.dp, vertical = 9.dp),
      verticalArrangement = Arrangement.spacedBy(4.dp),
  ) {
    Words(label, Look.note)
    Row(
        Modifier.heightIn(min = 32.dp),
        verticalAlignment = Alignment.CenterVertically,
        content = value,
    )
  }
}

@Composable
private fun TrafficCard(state: MemberState, nav: Navigator, actions: MemberActions) {
  val exit = state.exitNodes.find { it.id == state.exitNode }
  val offHere = state.trusted.exitOnly && state.trusted.paused.isNotEmpty()
  val names = state.trusted.networks.joinToString { it.name }
  Rows(
      if (state.exitLocked) null
      else {
        {
          Item(
              "Exit Node",
              when {
                exit == null -> "Internet goes out directly"
                offHere -> "Off on ${state.trusted.paused}, on again when you leave"
                else -> "Internet goes out there"
              },
              Glyphs.Globe,
              { nav.over = Over.ExitNode },
          ) {
            Value(
                when {
                  exit == null -> "None"
                  state.link == Link.Paused -> "Paused"
                  offHere -> "Off Here"
                  else -> exit.name
                }
            )
          }
        }
      },
      {
        Item(
            "Trusted Networks",
            when {
              state.trusted.networks.isEmpty() -> "ZTNET runs on every network"
              state.link == Link.Paused -> "Paused on ${state.trusted.paused}"
              else -> names
            },
            Glyphs.Wifi,
            { nav.open(Place.TrustedNetworks) },
        ) {
          Value(state.trusted.networks.size.toString())
        }
      },
      {
        SwitchRow(
            "Local Network Access",
            "Reach devices on this Wi-Fi while an exit is in use",
            state.lanAccess,
            Glyphs.Lan,
            onChange = actions::setLanAccess,
        )
      },
      {
        Item("DNS", state.dnsNote, Glyphs.Lines, { nav.open(Place.Settings) }) {
          Value(if (state.useDns) "Network" else "This Phone")
        }
      },
  )
}

val MemberState.dnsNote: String
  get() =
      when {
        !useDns -> "Names of the private network do not resolve"
        dnsSuffix.isEmpty() -> "Names resolve through the private network"
        else -> "Names under $dnsSuffix resolve through it"
      }

@Composable
private fun FirewallCard(state: MemberState, nav: Navigator) {
  val firewall = state.firewall
  Card {
    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
      Row(verticalAlignment = Alignment.CenterVertically) {
        Title("Firewall", Modifier.weight(1f), Look.subheading)
        TextLink("Open", { nav.open(Tab.Firewall) })
      }
      when {
        !firewall.supported -> Words("Needs Android 10 or later", Look.note)
        !firewall.on && firewall.rules.isNotEmpty() ->
            Words("Off. Your rules are kept but not enforced.", Look.note)
        firewall.rules.isNotEmpty() && !firewall.active ->
            Words(
                "Not running, so your rules are not enforced now",
                Look.note,
                color = Look.colors.danger,
            )
      }
      Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Figure("Blocked Apps", firewall.blocked.toLong(), Look.colors.danger)
        Figure("Limited", firewall.limited.toLong(), Look.colors.text)
        Figure("Tries This Week", firewall.attempts.sumOf { it.count }, Look.colors.warning)
      }
    }
  }
}

@Composable
private fun RowScope.Figure(label: String, value: Long, color: Color) {
  Column(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = Arrangement.SpaceBetween) {
    Words(label, Look.note)
    Words(value.toString(), Look.heading, color = if (value == 0L) Look.colors.text else color)
  }
}

@Composable
fun ExitSheet(state: MemberState, actions: MemberActions, onClose: () -> Unit) {
  LaunchedEffect(Unit) { actions.measureExits() }
  val choose = { id: String? ->
    actions.chooseExit(id)
    onClose()
  }
  Sheet("Exit Node", onClose) {
    Words("Addresses of ${state.networkLabel} never use the exit", Look.note)
    Column {
      Line()
      ExitRow(
          "None (Direct)",
          "Use the network you are on",
          state.exitNode == null,
          true,
          { choose(null) },
      ) {}
      if (!state.hideHints) {
        Line()
        val protonHint =
            if (state.firewall.supported) "Coming In A Future Update" else "Requires ZTNET Full"
        ExitRow("Proton", protonHint, false, false, {}) {}
      }
      for (exit in state.exitNodes) {
        Line()
        val detail =
            listOfNotNull(
                    exit.detail.ifEmpty { null },
                    exit.latencyMs?.takeIf { exit.online }?.let { "$it ms" },
                )
                .joinToString(" · ")
        val chosen = exit.id == state.exitNode
        ExitRow(exit.name, detail, chosen, exit.online || chosen, { choose(exit.id) }) {
          if (exit.online) Pill("Online", Tone.Good) else Pill("Offline", Tone.Quiet)
        }
      }
      Line()
    }
    if (state.exitNodes.isEmpty()) {
      Words("Your administrator has not offered an exit node to this phone.", Look.note)
    }
    Row(
        Modifier.fillMaxWidth()
            .toggleable(state.lanAccess, role = Role.Switch, onValueChange = actions::setLanAccess),
        verticalAlignment = Alignment.CenterVertically,
    ) {
      Column(Modifier.weight(1f)) {
        Words("Keep Local Network Reachable", Look.label)
        Words("Printers on this Wi-Fi skip the exit", Look.note)
      }
      Knob(state.lanAccess)
    }
  }
}

@Composable
private fun ExitRow(
    name: String,
    detail: String,
    chosen: Boolean,
    enabled: Boolean,
    onChoose: () -> Unit,
    end: @Composable () -> Unit,
) {
  Row(
      Modifier.fillMaxWidth()
          .selectable(chosen, enabled, Role.RadioButton, onClick = onChoose)
          .alpha(if (enabled) 1f else 0.5f)
          .heightIn(min = 56.dp)
          .padding(horizontal = 4.dp, vertical = 8.dp),
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(14.dp),
  ) {
    val ring = if (chosen) Look.colors.accent else Look.colors.off
    Box(
        Modifier.size(22.dp).border(2.dp, ring, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
      if (chosen) Box(Modifier.size(11.dp).clip(CircleShape).background(ring))
    }
    Column(Modifier.weight(1f)) {
      Words(name, Look.label.copy(fontWeight = FontWeight.SemiBold))
      if (detail.isNotEmpty()) Words(detail, Look.note)
    }
    end()
  }
}
