// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.tailscale.ipn.BuildConfig
import kotlinx.coroutines.delay

/** The whole member app: the current page, its bars, the sheet over it and a short message. */
@Composable
fun MemberUi(
    state: MemberState,
    nav: Navigator,
    actions: MemberActions,
    now: Now,
    message: String?,
    onMessageShown: () -> Unit,
    extras: @Composable () -> Unit = {},
) {
  Box(Modifier.fillMaxSize().background(Look.colors.background)) {
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
      if (state.firewall.revoked) {
        Box(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
          Notice(
              "VPN Access Was Revoked. Another VPN May Have Taken Over.",
              Tone.Warning,
              "VPN Settings",
              actions::openVpnSettings,
          )
        }
      }
      Box(Modifier.weight(1f)) {
        when (state.phase) {
          Phase.Loading ->
              Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Mark(Modifier.size(64.dp))
              }
          Phase.Join -> JoinScreen(state, actions, onBack = null)
          Phase.Waiting -> WaitingScreen(state, actions, now)
          Phase.Ready -> Ready(state, nav, actions, now, extras)
        }
      }
    }
    if (state.phase == Phase.Ready) nav.over?.let { OverPage(it, state, nav, actions) }
    if (message != null) {
      LaunchedEffect(message) {
        delay(5000)
        onMessageShown()
      }
      Box(
          Modifier.align(Alignment.BottomCenter)
              .navigationBarsPadding()
              .padding(start = 16.dp, end = 16.dp, bottom = 84.dp)
              .fillMaxWidth()
              .clip(RoundedCornerShape(10.dp))
              .background(Color(0xFF23303A))
              .clickable(onClickLabel = "Dismiss", onClick = onMessageShown)
              .padding(14.dp)
      ) {
        Words(message, Look.body, color = Color.White)
      }
    }
  }
}

@Composable
private fun Ready(
    state: MemberState,
    nav: Navigator,
    actions: MemberActions,
    now: Now,
    extras: @Composable () -> Unit,
) {
  Column(Modifier.fillMaxSize()) {
    Box(Modifier.weight(1f)) {
      when (val place = nav.pages.lastOrNull()) {
        null ->
            Column {
              TopBar(state, nav)
              when (nav.tab) {
                Tab.Home -> HomeScreen(state, nav, actions, now, extras)
                Tab.Firewall -> FirewallScreen(state, nav, actions)
                Tab.Activity -> ActivityScreen(state, nav, actions, now)
              }
            }
        Place.Join -> JoinScreen(state, actions, nav::back)
        Place.TrustedNetworks -> TrustedScreen(state, nav, actions, now)
        is Place.Rule -> RuleScreen(place.app, state, nav, actions, now)
        Place.Search -> SearchScreen(state, nav, actions, now)
        Place.Settings -> SettingsScreen(state, nav, actions)
        Place.Help -> HelpScreen(state, nav)
      }
    }
    if (nav.pages.isEmpty() || nav.pages.lastOrNull() is Place.Rule) BottomBar(nav)
  }
}

@Composable
private fun OverPage(over: Over, state: MemberState, nav: Navigator, actions: MemberActions) {
  val close = { nav.over = null }
  when (over) {
    Over.Menu -> MenuSheet(state, nav)
    Over.ExitNode -> ExitSheet(state, actions, close)
    Over.AddTrusted -> AddTrustedSheet(state, actions, close)
    Over.AddRule -> AddRuleSheet(state, nav, actions)
    is Over.AddSite -> AddSiteSheet(over.app, state, actions, close)
    Over.Rename -> RenameSheet(state, actions, close)
    Over.Leave -> LeaveSheet(state, actions, close)
    is Over.Restore -> RestoreSheet(over, actions, close)
  }
}

@Composable
private fun TopBar(state: MemberState, nav: Navigator) {
  Row(
      Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 10.dp),
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(10.dp),
  ) {
    Mark(Modifier.size(30.dp))
    Words("ZTNET", Look.heading.copy(fontSize = 20.sp), Modifier.weight(1f))
    GlyphButton(Glyphs.Search, "Search", { nav.open(Place.Search) }, framed = true)
    Row(
        Modifier.clip(CircleShape)
            .clickable(role = Role.Button) { nav.over = Over.Menu }
            .semantics { contentDescription = "Account Menu" },
        verticalAlignment = Alignment.CenterVertically,
    ) {
      Initials(state.member.ifEmpty { state.device })
      Box(Modifier.padding(10.dp)) { Glyph(Glyphs.Dots) }
    }
  }
}

@Composable
fun Initials(name: String, large: Boolean = false) {
  val letters =
      name
          .split(' ', '.', '@', '-')
          .filter { it.isNotEmpty() }
          .take(2)
          .joinToString("") { it.take(1).uppercase() }
  Box(
      Modifier.size(if (large) 44.dp else 36.dp).clip(CircleShape).background(Color(0xFF23303A)),
      contentAlignment = Alignment.Center,
  ) {
    Words(letters.ifEmpty { "Z" }, Look.label.copy(fontSize = 13.sp), color = Color.White)
  }
}

@Composable
private fun BottomBar(nav: Navigator) {
  val colors = Look.colors
  Column(Modifier.background(colors.bar)) {
    Line()
    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
      for ((tab, glyph) in
          listOf(
                  Tab.Home to Glyphs.Home,
                  Tab.Firewall to Glyphs.Shield,
                  Tab.Activity to Glyphs.Pulse,
              )
              .filter { BuildConfig.HAS_FIREWALL || it.first != Tab.Firewall }) {
        val on = nav.tab == tab
        Column(
            Modifier.weight(1f).selectable(on, role = Role.Tab) { nav.open(tab) },
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
          Box(
              Modifier.clip(CircleShape)
                  .background(if (on) colors.accentTint else Color.Transparent)
                  .padding(horizontal = 18.dp, vertical = 5.dp)
          ) {
            Glyph(glyph, if (on) colors.accentText else colors.muted)
          }
          Words(tab.name, Look.note, color = if (on) colors.accentText else colors.muted)
        }
      }
    }
  }
}

@Composable
private fun MenuSheet(state: MemberState, nav: Navigator) {
  Sheet("", { nav.over = null }) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(13.dp),
    ) {
      Initials(state.member.ifEmpty { state.device }, large = true)
      Column {
        Words(state.member.ifEmpty { state.device }, Look.label)
        Words(
            if (state.joined) "Member · ${state.device}" else "Not on a private network",
            Look.note,
        )
      }
    }
    Line()
    Column {
      Item("Settings", glyph = Glyphs.Settings, onClick = { nav.open(Place.Settings) })
      Item("Help", glyph = Glyphs.Help, onClick = { nav.open(Place.Help) })
      if (state.joined) {
        Box(
            Modifier.fillMaxWidth()
                .clickable(role = Role.Button) { nav.over = Over.Leave }
                .padding(14.dp)
        ) {
          Words("Sign Out", Look.label, color = Look.colors.danger)
        }
      }
    }
  }
}

@Composable
fun HelpScreen(state: MemberState, nav: Navigator) {
  Column(Modifier.fillMaxSize()) {
    BackBar("Help", nav::back)
    Page {
      for ((title, text) in
          listOf(
                  "Connect" to
                      "Joins this phone to ${state.networkLabel}. Your administrator decides what it can reach. Other devices stay private.",
                  "Exit Node" to
                      "Sends internet traffic out through another place. Addresses of the private network never use it.",
                  "Trusted Networks" to
                      "Networks where your home router already reaches the private network. With Pause At Home on, ZTNET pauses there and resumes when you leave. With it off, it stays connected there too. Off with the main switch is off everywhere.",
                  "Firewall" to
                      "Block an app on Wi-Fi or mobile data, limit it to chosen destinations, or let it skip the exit. Works with or without the private network. The private network and the local network stay open to every app.",
                  "Activity" to
                      "Shows the blocked attempts of the last seven days and the latest connection changes. The list stays on this phone, and allowed traffic is never recorded.",
              )
              .filter { BuildConfig.HAS_FIREWALL || it.first != "Firewall" }) {
        Card {
          Column(
              Modifier.padding(14.dp),
              verticalArrangement = Arrangement.spacedBy(4.dp),
          ) {
            Words(title, Look.label)
            Words(text, Look.body, color = Look.colors.muted)
          }
        }
      }
    }
  }
}
