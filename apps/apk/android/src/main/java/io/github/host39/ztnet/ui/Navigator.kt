// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

enum class Tab {
  Home,
  Firewall,
  Activity,
}

/** A page opened over a tab. */
sealed interface Place {
  data object Join : Place

  data object TrustedNetworks : Place

  data class Rule(val app: String) : Place

  data object Search : Place

  data object Settings : Place

  data object Help : Place
}

/** A sheet opened over the page. */
sealed interface Over {
  data object Menu : Over

  data object ExitNode : Over

  data object AddTrusted : Over

  data object AddRule : Over

  data class AddSite(val app: String) : Over

  data object Rename : Over

  data object Leave : Over

  data class Restore(val file: String, val preview: RestorePreview) : Over
}

/** Where the member is in the app. */
class Navigator {
  var tab by mutableStateOf(Tab.Home)
    private set

  var pages by mutableStateOf(emptyList<Place>())
    private set

  var over by mutableStateOf<Over?>(null)

  val canGoBack: Boolean
    get() = over != null || pages.isNotEmpty() || tab != Tab.Home

  fun open(tab: Tab) {
    this.tab = tab
    pages = emptyList()
    over = null
  }

  fun open(place: Place) {
    over = null
    if (pages.lastOrNull() != place) pages = pages + place
  }

  fun back() {
    when {
      over != null -> over = null
      pages.isNotEmpty() -> pages = pages.dropLast(1)
      else -> tab = Tab.Home
    }
  }

  fun home() = open(Tab.Home)
}
