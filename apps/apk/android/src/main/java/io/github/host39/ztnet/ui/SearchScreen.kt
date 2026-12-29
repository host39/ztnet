// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.tailscale.ipn.BuildConfig
import java.util.Locale

private data class Hit(
    val glyph: ImageVector,
    val title: String,
    val where: String,
    val open: () -> Unit,
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SearchScreen(state: MemberState, nav: Navigator, actions: MemberActions, now: Now) {
  var query by remember { mutableStateOf("") }
  val focus = remember { FocusRequester() }
  LaunchedEffect(Unit) { focus.requestFocus() }
  val words = query.trim().lowercase(Locale.ENGLISH)
  val explanation =
      if (!BuildConfig.HAS_FIREWALL || words.length < 3) null
      else state.firewall.explain(words, exitInUse = state.exitNode != null)
  val hits = if (words.length < 2) emptyList() else find(words, state, nav, now)
  Column(Modifier.fillMaxSize()) {
    Row(
        Modifier.fillMaxWidth().padding(start = 8.dp, end = 16.dp, top = 8.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
      GlyphButton(Glyphs.Back, "Back", nav::back)
      Input(
          query,
          { query = it },
          Modifier.weight(1f).focusRequester(focus),
          "Search",
          action = ImeAction.Search,
      )
    }
    Page {
      if (explanation != null) {
        Card {
          Column(
              Modifier.padding(14.dp),
              verticalArrangement = Arrangement.spacedBy(11.dp),
          ) {
            Words(explanation.text)
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
              Press(
                  "Open ${explanation.app.name} Rule",
                  { nav.open(Place.Rule(explanation.app.id)) },
              )
              explanation.attempt
                  ?.takeIf { it.reason != "network" }
                  ?.let { attempt ->
                    Press(
                        "Allow ${attempt.target}",
                        {
                          val access = state.firewall.access(attempt.app)
                          actions.setAccess(attempt.app, access.allowing(attempt.site))
                        },
                    )
                  }
            }
            Words("Based on this phone's rules and blocked attempts", Look.note)
          }
        }
      }
      if (hits.isNotEmpty()) {
        Rows(
            *hits
                .map { hit ->
                  @Composable {
                    Item(hit.title, glyph = hit.glyph, onClick = hit.open) {
                      Words(hit.where, Look.note)
                    }
                  }
                }
                .toTypedArray()
        )
      }
      when {
        words.length < 2 ->
            Words(
                "Find an app, a destination or a setting, or ask why an app is blocked.",
                Look.note,
            )
        hits.isEmpty() && explanation == null -> Words("Nothing found", Look.note)
      }
    }
  }
}

private fun find(words: String, state: MemberState, nav: Navigator, now: Now): List<Hit> {
  val firewall = state.firewall
  val pages =
      listOf(
              Triple("Exit Node", Glyphs.Globe) { nav.over = Over.ExitNode },
              Triple("Trusted Networks", Glyphs.Wifi) { nav.open(Place.TrustedNetworks) },
              Triple("Firewall", Glyphs.Shield) { nav.open(Tab.Firewall) },
              Triple("Activity", Glyphs.Pulse) { nav.open(Tab.Activity) },
              Triple("Help", Glyphs.Help) { nav.open(Place.Help) },
          )
          .filter { state.joined || it.first != "Exit Node" }
          .filter { BuildConfig.HAS_FIREWALL || it.first != "Firewall" }
          .map { (title, glyph, open) -> Hit(glyph, title, "Page", open) }
  val settings =
      listOf(
              "Network DNS",
              "Local Network Access",
              "Always-On VPN",
              "Theme",
              "Accent Colour",
              "Back Up",
              "Restore",
              "Device Name",
          )
          .map { Hit(Glyphs.Settings, it, "Settings") { nav.open(Place.Settings) } }
  val apps =
      firewall.listed().map { app ->
        Hit(Glyphs.Shield, app.name, firewall.access(app.id).summary) {
          nav.open(Place.Rule(app.id))
        }
      }
  val attempts =
      firewall.attempts
          .filter { it.app.isNotEmpty() }
          .map { attempt ->
            Hit(Glyphs.Pulse, attempt.target, "Blocked ${now.clock(attempt.last)}") {
              nav.open(Place.Rule(attempt.app))
            }
          }
  return (pages + settings + apps + attempts)
      .filter { words in it.title.lowercase(Locale.ENGLISH) }
      .take(30)
}
