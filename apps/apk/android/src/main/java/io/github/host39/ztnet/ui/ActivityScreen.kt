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

private const val SHOWN = 100

@Composable
fun ActivityScreen(state: MemberState, now: Now) {
  var filter by remember { mutableIntStateOf(0) }
  val changes = state.changes.filter { filter == 0 || now.isToday(it.at) }
  Page {
    Title("Connection Activity")
    Chips(listOf("All", "Today"), filter) { filter = it }
    if (changes.isNotEmpty()) {
      Card {
        changes.take(SHOWN).forEachIndexed { index, change ->
          if (index > 0) Line()
          ChangeRow(change, now)
        }
      }
    } else {
      Card { Words("No Connection Changes", Look.note, Modifier.padding(16.dp)) }
    }
    Note("Connection Activity Stays on This Phone.", Glyphs.Lock)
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
