// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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

private data class Hit(
    val glyph: ImageVector,
    val title: String,
    val where: String,
    val open: () -> Unit,
)

@Composable
fun SearchScreen(state: MemberState, nav: Navigator) {
  var query by remember { mutableStateOf("") }
  val focus = remember { FocusRequester() }
  val words = query.trim()
  LaunchedEffect(Unit) { focus.requestFocus() }
  val hits = if (words.length < 2) emptyList() else find(words, state, nav)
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
      when {
        words.length < 2 -> Words("Find a Page or Setting", Look.note)
        hits.isEmpty() -> Words("Nothing Found", Look.note)
        else ->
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
    }
  }
}

private fun find(words: String, state: MemberState, nav: Navigator): List<Hit> {
  val pages = buildList {
    if (state.joined) add(Hit(Glyphs.Globe, "Exit Node", "Page") { nav.over = Over.ExitNode })
    add(Hit(Glyphs.Wifi, "Trusted Networks", "Page") { nav.open(Place.TrustedNetworks) })
    if (state.firewall.supported)
        add(Hit(Glyphs.Shield, "Firewall", "Page") { nav.open(Tab.Firewall) })
    add(Hit(Glyphs.Pulse, "Connection Activity", "Page") { nav.open(Tab.Activity) })
    add(Hit(Glyphs.Help, "Help", "Page") { nav.open(Place.Help) })
  }
  val settings =
      listOf(
              "Network DNS",
              "Local Network Access",
              "Always-On VPN",
              "Theme",
              "Accent Colour",
              "Hide Hints",
              "Back Up",
              "Restore",
              "Device Name",
          )
          .map { Hit(Glyphs.Settings, it, "Settings") { nav.open(Place.Settings) } }
  return (pages + settings).filter { it.title.contains(words, ignoreCase = true) }
}
