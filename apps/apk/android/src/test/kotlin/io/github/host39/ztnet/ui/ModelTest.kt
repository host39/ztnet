// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import java.time.Instant
import java.time.ZoneOffset
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelTest {
  private val now = Instant.parse("2026-12-22T10:30:00Z")
  private val at = now.epochSecond

  @Test
  fun changesSkipRepeatsAndTheStartThatFollowsAResume() {
    val resumed = listOf(Change(at, Change.RESUMED, "Home"))
    assertEquals(resumed, Change.add(resumed, Change(at + 5, Change.ON)))
    assertEquals(2, Change.add(resumed, Change(at + 600, Change.ON)).size)
    val off = listOf(Change(at, Change.OFF))
    assertEquals(off, Change.add(off, Change(at + 5, Change.OFF)))
    val exit = Change.add(off, Change(at + 5, Change.EXIT_OFF, "Home"))
    assertEquals(exit, Change.add(exit, Change(at + 9, Change.OFF)))
    val many =
        (1..200L).fold(emptyList<Change>()) { all, i ->
          Change.add(all, Change(i, if (i % 2 == 0L) Change.ON else Change.OFF))
        }
    assertEquals(100, many.size)
    assertEquals(200L, many.first().at)
  }

  @Test
  fun homeSaysWhyTheConnectionIsAsItIs() {
    val home = MemberState(network = "Home Lab", trusted = Trusted(paused = "Home"))
    fun reason(link: Link, vararg changes: Change) =
        home.copy(link = link, changes = changes.toList()).linkReason(now, ZoneOffset.UTC)
    assertEquals(
        "On Home since 10:20",
        reason(Link.Paused, Change(at - 600, Change.PAUSED, "Home")),
    )
    assertEquals(
        "Resumed 10:20 · you left Home",
        reason(Link.Connected, Change(at - 600, Change.RESUMED, "Home")),
    )
    assertEquals(
        "Resumed 10:20 · you changed Pause At Home",
        reason(Link.Connected, Change(at - 600, Change.RESUMED)),
    )
    assertEquals("To Home Lab", reason(Link.Connected))
    assertEquals("Yesterday 09:30", clock(at - 90_000, now, ZoneOffset.UTC))
    assertEquals("Dec 12", clock(at - 864_000, now, ZoneOffset.UTC))
  }

  @Test
  fun pauseAtHomeSaysWhatItDoes() {
    val home = TrustedNetwork("Home", check = "192.0.2.1:443", pin = "")
    val trusted = Trusted(networks = listOf(home))
    assertEquals("Trust your home network first", Trusted().pauseNote)
    assertEquals("Pauses on Home", trusted.pauseNote)
    assertEquals(
        "Paused until you leave Home. Turn this off to connect here",
        trusted.copy(paused = "Home").pauseNote,
    )
    assertEquals(
        "Off, so ZTNET also stays on at Home",
        trusted.copy(enabled = false).pauseNote,
    )
  }

  @Test
  fun aRestoreShowsOnlyWhatItChanges() {
    // As Libtailscale.backupPreview writes it, with fields the sheet does not show.
    val document =
        """{"format":"ztnet-backup","version":1,"platform":"android","created":"2026-12-20T10:00:00Z",
        "firewall":{"apps":%s},"trusted":{"enabled":%s,"home":"pause","networks":[]},
        "network":{"control_url":"https://net.example.com","exit_node":"%s","exit_node_lan_access":true,
        "accept_dns":true,"accept_routes":true}}"""
    val current = document.format("[]", "true", "exit.lab.example.com")
    val backup = document.format("""[{"app":"com.example.browser","mode":"block"}]""", "false", "")
    val preview = Json {
      ignoreUnknownKeys = true
    }
        .decodeFromString<RestorePreview>("""{"current":$current,"backup":$backup,"skipped":[]}""")
    assertEquals(
        listOf(
            Difference("App Rules", "0", "1"),
            Difference("Pause At Home", "On", "Off"),
            Difference("Exit Node", "exit", "None"),
        ),
        preview.differences,
    )
    assertEquals(emptyList<Difference>(), preview.copy(backup = preview.current).differences)
  }

  @Test
  fun typedAddressesAreCheckedBeforeTheyAreUsed() {
    assertEquals("https://net.example.com", serverUrl(" net.example.com/ "))
    assertEquals("http://192.0.2.1:8080", serverUrl("http://192.0.2.1:8080"))
    assertNull(serverUrl(""))
    assertNull(serverUrl("my server"))
    assertTrue(unencrypted("http://192.0.2.1:8080"))
    assertFalse(unencrypted("https://net.example.com"))
    assertEquals("jamies-phone", hostName("Jamie’s Phone "))
    assertEquals("", hostName("!!"))
  }
}
