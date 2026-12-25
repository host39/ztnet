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
  private val app = "org.example.app"

  private fun attempt(domain: String, reason: String, destination: String = "198.51.100.4") =
      Attempt(app, destination, domain, reason, 2, at - 60, at)

  @Test
  fun switchesBecomeRulesAndComeBack() {
    val cases =
        mapOf(
            Access() to null,
            Access(wifi = false, mobile = false) to AppRule(app, "block"),
            Access(mobile = false) to AppRule(app, "allow", networks = Networks(true, false)),
            Access(skipExit = true) to AppRule(app, "allow", skipExit = true),
            Access(limited = true, sites = listOf("example.com")) to
                AppRule(app, "limit", listOf("example.com")),
            Access(wifi = false, limited = true, sites = listOf("example.com")) to
                AppRule(app, "limit", listOf("example.com"), Networks(false, true)),
        )
    for ((access, rule) in cases) {
      assertEquals(rule, access.rule(app))
      assertEquals(access, rule.access())
    }
  }

  @Test
  fun removingTheLastDestinationBlocksTheApp() {
    assertEquals(AppRule(app, "block"), Access(limited = true, sites = emptyList()).rule(app))
  }

  @Test
  fun allowOnABlockedAppOpensOnlyThatDestination() {
    val access = Access(wifi = false, mobile = false).allowing("example.com")
    assertEquals(AppRule(app, "limit", listOf("example.com")), access.rule(app))
    assertEquals(
        listOf("example.com", "example.org"),
        access.allowing("example.org").allowing("example.org").sites,
    )
  }

  @Test
  fun aChangedRuleKeepsItsPlace() {
    val other = AppRule("org.example.other", "block")
    val rules = listOf(AppRule(app, "block"), other)
    val limited = Access(limited = true, sites = listOf("example.com"))
    assertEquals(listOf(limited.rule(app), other), rules.with(app, limited).apps)
    assertEquals(listOf(other), rules.with(app, Access()).apps)
    assertEquals(3, rules.with("org.example.new", Access(wifi = false)).apps.size)
  }

  @Test
  fun anAttemptIsOpenOnlyWhenItsRuleLetsItThrough() {
    val limited = AppRule(app, "limit", listOf("example.com"))
    assertTrue(attempt("api.example.com", "site").opensNow(limited))
    assertFalse(attempt("badexample.com", "site").opensNow(limited))
    assertFalse(attempt("example.com", "app").opensNow(AppRule(app, "block")))
    assertTrue(attempt("example.com", "app").opensNow(null))
    val wifiOnly = AppRule(app, "allow", networks = Networks(true, false))
    assertFalse(attempt("example.com", "network").opensNow(wifiOnly))
    assertEquals("198.51.100.4/32", attempt("", "site").site)
    assertEquals("2001:db8::1/128", attempt("", "site", "2001:db8::1").site)
  }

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
    val backup = document.format("""[{"app":"$app","mode":"block"}]""", "false", "")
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
  fun appsWithRulesComeFirstAndThenTheMembersOwn() {
    val firewall =
        FirewallState(
            rules =
                listOf(AppRule("org.example.phone", "block"), AppRule("org.example.gone", "block")),
            apps =
                listOf(
                    AppInfo("org.example.browser", "Browser", system = true),
                    AppInfo("org.example.phone", "Phone", system = true),
                    AppInfo("org.example.game", "Game"),
                ),
        )
    val listed = firewall.listed()
    assertEquals(
        listOf("org.example.gone", "org.example.phone", "org.example.game", "org.example.browser"),
        listed.map { it.id },
    )
    assertEquals(listOf(false, true, false, true), listed.map { it.system })
  }

  @Test
  fun searchExplainsAnApp() {
    val firewall =
        FirewallState(
            rules = listOf(AppRule(app, "limit", listOf("example.com"))),
            apps = listOf(AppInfo(app, "Signal"), AppInfo("org.example.sig", "Sig")),
            attempts = listOf(attempt("example.net", "site")),
        )
    val why = firewall.explain("why is Signal blocked", exitInUse = false)!!
    assertEquals(app, why.app.id)
    assertEquals(
        "Signal is limited to example.com. It tried example.net 2 times this week and was stopped.",
        why.text,
    )
    assertEquals("example.net", why.attempt?.target)
    assertNull(firewall.explain("why is the sky blue", exitInUse = false))
    assertEquals(
        "The firewall is off, so Signal may connect to anything.",
        firewall.copy(on = false).explain("signal", false)!!.text.substringBefore(" It"),
    )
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
    assertEquals("example.com", siteOf("https://Example.com/path"))
    assertEquals("example.com", siteOf("*.example.com"))
    assertEquals("192.0.2.0/24", siteOf("192.0.2.0/24"))
    assertEquals("192.0.2.1/32", siteOf("192.0.2.1"))
    assertEquals("2001:db8::1/128", siteOf("2001:db8::1"))
    assertNull(siteOf("example"))
    assertNull(siteOf("two words.com"))
  }
}
