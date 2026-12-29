// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import java.util.Locale

@Composable
private fun AppIcon(app: AppInfo, actions: MemberActions, large: Boolean = false) {
  val icon by produceState<ImageBitmap?>(null, app.id) { value = actions.icon(app.id) }
  AppTile(app.name, icon, large)
}

/** The installed apps and those with a rule or an attempt, the ones that need a look first. */
fun FirewallState.listed(): List<AppInfo> {
  val known = apps.map { it.id }.toSet()
  val others =
      (rules.map { it.app } + attempts.map { it.app })
          .distinct()
          .filter { it !in known && it.isNotEmpty() }
          .map { AppInfo(it, it) }
  return (apps + others).sortedWith(
      compareByDescending<AppInfo> { rule(it.id) != null }
          .thenByDescending { tries(it.id) }
          .thenBy { it.system }
          .thenBy { it.name.lowercase(Locale.ENGLISH) }
  )
}

@Composable
fun FirewallScreen(state: MemberState, nav: Navigator, actions: MemberActions) {
  val firewall = state.firewall
  var group by rememberSaveable { mutableIntStateOf(0) }
  var filter by rememberSaveable { mutableIntStateOf(0) }
  val listed = remember(firewall.apps, firewall.rules, firewall.attempts) { firewall.listed() }
  val shown = listed.filter { app ->
    val access = firewall.access(app.id)
    val inGroup = group == 2 || app.system == (group == 1)
    inGroup &&
        when (filter) {
          1 -> access.blocked
          2 -> access.limited && !access.blocked
          3 -> access.skipExit
          else -> true
        }
  }
  LazyColumn(
      Modifier.fillMaxSize(),
      contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 20.dp),
  ) {
    item {
      Column(
          Modifier.padding(bottom = 14.dp),
          verticalArrangement = Arrangement.spacedBy(13.dp),
      ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
          Title("Firewall", Modifier.weight(1f))
          if (firewall.supported) {
            Press("Add Rule", { nav.over = Over.AddRule }, kind = Kind.Primary, glyph = Glyphs.Plus)
          }
        }
        if (firewall.supported) FirewallHead(state, nav, actions)
        else Notice("The firewall needs Android 10 or later.", Tone.Warning)
        if (firewall.supported) {
          Segments(listOf("User Apps", "System Apps", "All Apps"), group) { group = it }
          Chips(listOf("Any Access", "Blocked", "Limited", "Skips Exit"), filter) { filter = it }
        }
      }
    }
    if (firewall.supported) {
      if (shown.isEmpty()) {
        item {
          Card {
            Words(
                if (firewall.apps.isEmpty()) "Reading the installed apps" else "No app like this",
                Look.note,
                Modifier.padding(16.dp),
            )
          }
        }
      }
      itemsIndexed(shown, key = { _, app -> app.id }) { index, app ->
        AppRow(app, firewall, nav, actions, index == 0, index == shown.lastIndex)
      }
    }
  }
}

@Composable
private fun FirewallHead(state: MemberState, nav: Navigator, actions: MemberActions) {
  val firewall = state.firewall
  val network = state.joined && state.link != Link.Off
  Segments(
      listOf("Network", "Firewall", "Both"),
      when {
        network && firewall.on -> 2
        firewall.on -> 1
        network -> 0
        else -> null
      },
      enabled = !state.switchLocked,
  ) { mode ->
    actions.setFirewall(mode != 0)
    when {
      mode == 1 -> if (network) actions.connect(false)
      !state.joined -> nav.open(Place.Join)
      !network -> actions.connect(true)
    }
  }
  when {
    firewall.error.isNotEmpty() ->
        Notice("The saved rules could not be read: ${firewall.error}", Tone.Danger)
    firewall.damaged && firewall.rules.isEmpty() ->
        Notice("The saved rules were damaged and no rule is in force. Add them again.", Tone.Danger)
    firewall.damaged ->
        Notice(
            "The saved rules were damaged. The last good copy holds; change a rule to save it anew.",
            Tone.Warning,
        )
    firewall.rules.isEmpty() -> Words("Every app is allowed until you give it a rule", Look.note)
    !firewall.on ->
        Notice("The firewall is off. Your rules are kept but not enforced.", Tone.Warning)
    firewall.vpnError.isNotEmpty() ->
        Notice(
            "The firewall could not start and ZTNET keeps trying: ${firewall.vpnError}",
            Tone.Danger,
        )
    !firewall.active ->
        Notice("The firewall is not running.", Tone.Danger, "Start") { actions.setFirewall(true) }
    firewall.lockdown == false ->
        Notice(
            "Apps are free while ZTNET is not running. Turn on Always-On VPN and Block Connections Without VPN to keep your blocks.",
            Tone.Warning,
            "Open",
            actions::openVpnSettings,
        )
  }
}

@Composable
private fun AppRow(
    app: AppInfo,
    firewall: FirewallState,
    nav: Navigator,
    actions: MemberActions,
    first: Boolean,
    last: Boolean,
) {
  val access = firewall.access(app.id)
  val tries = firewall.tries(app.id)
  val shape =
      RoundedCornerShape(
          topStart = if (first) 12.dp else 0.dp,
          topEnd = if (first) 12.dp else 0.dp,
          bottomStart = if (last) 12.dp else 0.dp,
          bottomEnd = if (last) 12.dp else 0.dp,
      )
  Row(
      Modifier.fillMaxWidth()
          .clip(shape)
          .background(Look.colors.card)
          .border(0.5.dp, Look.colors.border, shape)
          .clickable(role = Role.Button) { nav.open(Place.Rule(app.id)) }
          .heightIn(min = 60.dp)
          .padding(horizontal = 12.dp, vertical = 8.dp),
      horizontalArrangement = Arrangement.spacedBy(10.dp),
      verticalAlignment = Alignment.CenterVertically,
  ) {
    AppIcon(app, actions)
    Column(Modifier.weight(1f)) {
      Words(app.name, Look.label, maxLines = 1)
      Words(access.summary + if (tries > 0) " · ${tries(tries)}" else "", Look.note)
    }
    NetworkButton(Glyphs.Wifi, "${app.name} On Wi-Fi", access.wifi) {
      actions.setAccess(app.id, access.copy(wifi = it))
    }
    NetworkButton(Glyphs.Bars, "${app.name} On Mobile Data", access.mobile) {
      actions.setAccess(app.id, access.copy(mobile = it))
    }
  }
}

@Composable
private fun NetworkButton(
    glyph: ImageVector,
    label: String,
    on: Boolean,
    onChange: (Boolean) -> Unit,
) {
  val colors = Look.colors
  Box(
      Modifier.size(44.dp)
          .clip(RoundedCornerShape(9.dp))
          .background(if (on) colors.accentTint else colors.dangerTint)
          .toggleable(on, role = Role.Switch, onValueChange = onChange)
          .semantics { contentDescription = label },
      contentAlignment = Alignment.Center,
  ) {
    Glyph(glyph, if (on) colors.accentText else colors.danger)
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RuleScreen(
    id: String,
    state: MemberState,
    nav: Navigator,
    actions: MemberActions,
    now: Now,
) {
  val firewall = state.firewall
  val app = AppInfo(id, firewall.name(id))
  val access = firewall.access(id)
  // Destinations switched off stay at hand until the member leaves the page.
  var kept by remember(id) { mutableStateOf(emptyList<String>()) }
  Column(Modifier.fillMaxSize()) {
    BackBar("App Rule", nav::back)
    Page {
      Row(
          verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(13.dp),
      ) {
        AppIcon(app, actions, large = true)
        Column {
          Words(app.name, Look.subheading)
          val tries = firewall.tries(id)
          Words(access.summary + if (tries > 0) " · ${tries(tries)} this week" else "", Look.note)
        }
      }
      Rows(
          {
            SwitchRow(
                "Wi-Fi",
                if (access.wifi) "Allowed" else "Blocked",
                access.wifi,
                Glyphs.Wifi,
            ) {
              actions.setAccess(id, access.copy(wifi = it))
            }
          },
          {
            SwitchRow(
                "Mobile Data",
                if (access.mobile) "Allowed" else "Blocked",
                access.mobile,
                Glyphs.Bars,
            ) {
              actions.setAccess(id, access.copy(mobile = it))
            }
          },
          {
            SwitchRow(
                "Skip Exit Node",
                "Use the normal connection",
                access.skipExit,
                Glyphs.Globe,
            ) {
              actions.setAccess(id, access.copy(skipExit = it))
            }
          },
      )
      Card {
        SwitchRow(
            "Limit To Destinations",
            if (access.limited) "Everything else is blocked" else "Any destination",
            access.limited,
        ) { limit ->
          when {
            !limit -> {
              kept = access.sites
              actions.setAccess(id, access.copy(limited = false, sites = emptyList()))
            }
            kept.isEmpty() -> nav.over = Over.AddSite(id)
            else -> actions.setAccess(id, access.limitedTo(kept))
          }
        }
        if (access.limited) {
          FlowRow(
              Modifier.padding(start = 14.dp, end = 14.dp, bottom = 14.dp),
              horizontalArrangement = Arrangement.spacedBy(8.dp),
              verticalArrangement = Arrangement.spacedBy(8.dp),
          ) {
            for (site in access.sites) {
              SiteChip(site) { actions.setAccess(id, access.copy(sites = access.sites - site)) }
            }
            Press("Add", { nav.over = Over.AddSite(id) }, glyph = Glyphs.Plus)
          }
          if (access.sites.size == 1) {
            Words(
                "Removing the last destination blocks the app",
                Look.note,
                Modifier.padding(start = 14.dp, end = 14.dp, bottom = 14.dp),
            )
          }
        }
      }
      val attempts = firewall.attemptsOf(id)
      if (attempts.isNotEmpty()) {
        Card {
          Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Title("Connection Attempts", Modifier.weight(1f), Look.subheading)
            Words("This Week", Look.note)
          }
          for (attempt in attempts.take(30)) {
            Line()
            AttemptRow(
                attempt.target,
                true,
                "${attempt.why} · ${tries(attempt.count)} · ${now.clock(attempt.last)}",
                attempt,
                state,
                nav,
                actions,
            )
          }
        }
      }
      if (firewall.rule(id) != null) {
        Press(
            "Remove Rule",
            { actions.setAccess(id, Access()) },
            Modifier.fillMaxWidth(),
            Kind.Danger,
            large = true,
        )
      }
    }
  }
}

/** Limits an app to these destinations; a blocked one gets its networks back for them. */
private fun Access.limitedTo(sites: List<String>): Access =
    if (blocked) copy(wifi = true, mobile = true, limited = true, sites = sites)
    else copy(limited = true, sites = sites)

@Composable
private fun SiteChip(site: String, onRemove: () -> Unit) {
  Row(
      Modifier.clip(RoundedCornerShape(8.dp))
          .background(Look.colors.quietTint)
          .clickable(onClickLabel = "Remove", role = Role.Button, onClick = onRemove)
          .heightIn(min = 36.dp)
          .padding(horizontal = 10.dp, vertical = 7.dp),
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(7.dp),
  ) {
    Words(site, Look.mono, Modifier.weight(1f, fill = false))
    Glyph(Glyphs.Close, Look.colors.muted, Modifier.size(13.dp))
  }
}

/** One blocked attempt with what the member can do about it. */
@Composable
fun AttemptRow(
    title: String,
    mono: Boolean,
    note: String,
    attempt: Attempt,
    state: MemberState,
    nav: Navigator,
    actions: MemberActions,
    detail: String = "",
) {
  val access = state.firewall.access(attempt.app)
  val open = attempt.opensNow(state.firewall.rule(attempt.app))
  Row(
      Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 9.dp),
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(10.dp),
  ) {
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
      Row(
          verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(7.dp),
      ) {
        Words(title, if (mono) Look.mono else Look.label, Modifier.weight(1f, fill = false))
        if (!mono) Pill("Blocked", Tone.Danger)
      }
      if (detail.isNotEmpty()) Words(detail, Look.mono)
      Words(note, Look.note)
    }
    when {
      attempt.app.isEmpty() -> {}
      open && attempt.site in access.sites ->
          Press(
              "Block",
              { actions.setAccess(attempt.app, access.copy(sites = access.sites - attempt.site)) },
          )
      open -> Pill("Allowed Now", Tone.Good)
      attempt.reason == "network" || access.limited && access.blocked ->
          Press("Open Rule", { nav.open(Place.Rule(attempt.app)) })
      else -> Press("Allow", { actions.setAccess(attempt.app, access.allowing(attempt.site)) })
    }
  }
}

@Composable
fun AddRuleSheet(state: MemberState, nav: Navigator, actions: MemberActions) {
  var query by remember { mutableStateOf("") }
  val apps =
      state.firewall.apps
          .filter {
            state.firewall.rule(it.id) == null &&
                it.name.lowercase(Locale.ENGLISH).contains(query.trim().lowercase(Locale.ENGLISH))
          }
          .sortedBy { it.system }
  Sheet("Add App Rule", { nav.over = null }) {
    Field("App", query, { query = it })
    Column {
      for (app in apps.take(40)) {
        Line()
        Row(
            Modifier.fillMaxWidth()
                .clickable(role = Role.Button) { nav.open(Place.Rule(app.id)) }
                .padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
          AppIcon(app, actions)
          Words(app.name, Look.label, Modifier.weight(1f))
          if (app.system) Words("System", Look.note)
        }
      }
    }
    if (apps.isEmpty()) Words("No app like this without a rule", Look.note)
    if (apps.size > 40) {
      Words("${apps.size - 40} more. Type a name to find one.", Look.note, align = TextAlign.Center)
    }
  }
}

@Composable
fun AddSiteSheet(id: String, state: MemberState, actions: MemberActions, onClose: () -> Unit) {
  var text by remember { mutableStateOf("") }
  val access = state.firewall.access(id)
  val site = siteOf(text)
  val suggestions =
      state.firewall
          .attemptsOf(id)
          .map { it.site }
          .distinct()
          .filter { it !in access.sites }
          .take(5)
  val add = { value: String ->
    actions.setAccess(id, access.limitedTo(access.sites + value))
    onClose()
  }
  Sheet("Add Destination", onClose) {
    Field(
        "Domain Or IP Range",
        text,
        { text = it },
        mono = true,
        type = KeyboardType.Uri,
    )
    Words("A domain includes its subdomains. Everything not listed is blocked.", Look.note)
    if (text.isNotBlank() && site == null) {
      Words(
          "Enter a domain like example.com or a range like 192.0.2.0/24",
          Look.note,
          color = Look.colors.danger,
      )
    }
    if (suggestions.isNotEmpty()) {
      Words("Blocked Lately", Look.label)
      Column {
        for (suggestion in suggestions) {
          Line()
          Row(
              Modifier.fillMaxWidth()
                  .clickable(role = Role.Button) { add(suggestion) }
                  .padding(vertical = 11.dp),
              verticalAlignment = Alignment.CenterVertically,
          ) {
            Words(suggestion, Look.mono, Modifier.weight(1f))
            Glyph(Glyphs.Plus, Look.colors.accentText, Modifier.size(16.dp))
          }
        }
      }
    }
    Press(
        "Add Destination",
        { site?.let(add) },
        Modifier.fillMaxWidth(),
        Kind.Primary,
        enabled = site != null && site !in access.sites,
        large = true,
    )
  }
}
