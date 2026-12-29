// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.tailscale.ipn.BuildConfig

private const val SHOWN = 100

@Composable
fun ActivityScreen(state: MemberState, nav: Navigator, actions: MemberActions, now: Now) {
  var filter by remember { mutableIntStateOf(0) }
  val attempts =
      state.firewall.attempts.filter { filter != 2 && (filter != 3 || now.isToday(it.last)) }
  val changes =
      state.changes.filter {
        if (BuildConfig.HAS_FIREWALL) filter != 1 && (filter != 3 || now.isToday(it.at))
        else filter != 1 || now.isToday(it.at)
      }
  Page {
    Title("Activity")
    val choices =
        if (BuildConfig.HAS_FIREWALL) listOf("All", "Blocked", "Connection", "Today")
        else listOf("All", "Today")
    Chips(choices, filter) { filter = it }
    if (attempts.isNotEmpty()) {
      Card {
        attempts.take(SHOWN).forEachIndexed { index, attempt ->
          if (index > 0) Line()
          AttemptRow(
              state.firewall.name(attempt.app),
              false,
              listOfNotNull(
                      now.clock(attempt.last),
                      attempt.why,
                      if (attempt.count > 1) tries(attempt.count) else null,
                  )
                  .joinToString(" · "),
              attempt,
              state,
              nav,
              actions,
              attempt.target,
          )
        }
      }
      if (attempts.size > SHOWN) {
        Words("${attempts.size - SHOWN} older attempts are not shown", Look.note)
      }
    }
    if (changes.isNotEmpty()) {
      Card {
        changes.take(SHOWN).forEachIndexed { index, change ->
          if (index > 0) Line()
          ChangeRow(change, now)
        }
      }
    }
    if (attempts.isEmpty() && changes.isEmpty()) {
      Card {
        Words(
            when {
              filter != 0 -> "Nothing like this"
              BuildConfig.HAS_FIREWALL ->
                  "Nothing yet. Blocked attempts and connection changes show up here."
              else -> "Nothing yet. Connection changes show up here."
            },
            Look.note,
            Modifier.padding(16.dp),
        )
      }
    }
    Note("This list stays on this phone. Allowed traffic is not recorded.", Glyphs.Lock)
  }
}

@Composable
fun ChangeRow(change: Change, now: Now) {
  Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 9.dp)) {
    Row {
      Words(change.title, Look.label, Modifier.weight(1f))
      Words(now.clock(change.at), Look.note)
    }
    Words(change.reason, Look.note)
  }
}
