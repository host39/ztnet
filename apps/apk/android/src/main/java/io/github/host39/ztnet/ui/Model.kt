// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Which screen the app starts on. */
enum class Phase {
  Loading,
  Join,
  Waiting,
  Ready,
}

enum class Link {
  Connected,
  Connecting,
  Paused,
  Off,
  NotJoined,
}

/** Everything the member's screens show. The screens hold no other state of the device. */
data class MemberState(
    val phase: Phase = Phase.Loading,
    val link: Link = Link.Off,
    val network: String = "",
    val server: String = "",
    val selfHosted: Boolean = true,
    val member: String = "",
    val device: String = "",
    val ipv4: String = "",
    val ipv6: String = "",
    val dnsName: String = "",
    /** While the server checks an invite token. */
    val joining: Boolean = false,
    val requestedAt: Long = 0,
    val switchLocked: Boolean = false,
    val keyExpires: Boolean = false,
    val healthWarnings: Int = 0,
    val exitNode: String? = null,
    val exitNodes: List<ExitOption> = emptyList(),
    val exitLocked: Boolean = false,
    val lanAccess: Boolean = true,
    val useDns: Boolean = true,
    val dnsSuffix: String = "",
    val trusted: Trusted = Trusted(),
    val nameInBackground: Boolean = true,
    val firewall: FirewallState = FirewallState(),
    val changes: List<Change> = emptyList(),
    val theme: ThemeChoice = ThemeChoice.System,
    val accent: Int = 0,
    val hideHints: Boolean = false,
) {
  val joined: Boolean
    get() = link != Link.NotJoined

  /** The network's name in a sentence. */
  val networkLabel: String
    get() = network.ifEmpty { "the private network" }
}

enum class ThemeChoice {
  Light,
  Dark,
  System,
}

data class ExitOption(
    val id: String,
    val name: String,
    val detail: String,
    val online: Boolean,
    val latencyMs: Int? = null,
)

@Serializable
data class TrustedNetwork(
    val name: String,
    val ssid: String = "",
    val check: String,
    val pin: String,
)

/** `Libtailscale.trustedStatus`. */
@Serializable
data class Trusted(
    val enabled: Boolean = true,
    val home: String = HOME_PAUSE,
    val networks: List<TrustedNetwork> = emptyList(),
    val paused: String = "",
    /** The saved list could not be read; the last good copy, or nothing, holds. */
    val damaged: Boolean = false,
) {
  val exitOnly: Boolean
    get() = home == HOME_EXIT

  /** What Pause At Home does now, under its switch. */
  val pauseNote: String
    get() {
      val names = networks.joinToString(" and ") { it.name }
      val what = if (exitOnly) "the exit node" else "ZTNET"
      return when {
        names.isEmpty() -> "Trust your home network first"
        !enabled -> "Off, so $what also stays on at $names"
        paused.isEmpty() ->
            if (exitOnly) "Turns the exit node off on $names" else "Pauses on $names"
        exitOnly -> "The exit node is off until you leave $paused. Turn this off to use it here"
        else -> "Paused until you leave $paused. Turn this off to connect here"
      }
    }

  companion object {
    const val HOME_PAUSE = "pause"
    const val HOME_EXIT = "exit"
  }
}

/** The network the device is on now, for the Add Trusted Network sheet. */
data class Here(val ssid: String, val check: String, val pin: String, val error: String = "")

@Serializable data class Networks(val wifi: Boolean, val mobile: Boolean)

/** One rule of the firewall's document (docs/firewall.md). */
@Serializable
data class AppRule(
    val app: String,
    val mode: String,
    val sites: List<String> = emptyList(),
    val networks: Networks? = null,
    @SerialName("skip_exit") val skipExit: Boolean = false,
)

@Serializable data class RuleDocument(val apps: List<AppRule> = emptyList())

/** A blocked attempt; repeats fold into one. */
@Serializable
data class Attempt(
    val app: String,
    val destination: String,
    val domain: String = "",
    val reason: String,
    val count: Long,
    val first: Long,
    val last: Long,
) {
  val target: String
    get() = domain.ifEmpty { destination }

  /** The destination as a rule's site: the domain, or the one address as a CIDR. */
  val site: String
    get() = domain.ifEmpty {
      if (destination.contains(':')) "$destination/128" else "$destination/32"
    }

  val why: String
    get() =
        when (reason) {
          "app" -> "App is blocked"
          "network" -> "Not allowed on this kind of network"
          else -> "Not in its destinations"
        }
}

/** An app of the phone. Without `system` the member installed it. */
data class AppInfo(val id: String, val name: String, val system: Boolean = false)

data class FirewallState(
    val supported: Boolean = true,
    /** The member's choice. With no rules there is nothing to enforce either way. */
    val on: Boolean = true,
    /** Whether the rules are enforced right now. */
    val active: Boolean = false,
    val revoked: Boolean = false,
    val alwaysOn: Boolean? = null,
    val lockdown: Boolean? = null,
    val error: String = "",
    /** Why the firewall's VPN could not be built; ZTNET keeps trying. */
    val vpnError: String = "",
    /** The saved rules could not be read; the last good copy, or nothing, holds. */
    val damaged: Boolean = false,
    val rules: List<AppRule> = emptyList(),
    val apps: List<AppInfo> = emptyList(),
    val attempts: List<Attempt> = emptyList(),
) {
  fun rule(app: String): AppRule? = rules.find { it.app == app }

  fun access(app: String): Access = rule(app).access()

  fun name(app: String): String =
      if (app.isEmpty()) "Android" else apps.find { it.id == app }?.name ?: app

  fun attemptsOf(app: String): List<Attempt> = attempts.filter { it.app == app }

  fun tries(app: String): Long = attemptsOf(app).sumOf { it.count }

  val blocked: Int
    get() = rules.count { it.access().blocked }

  val limited: Int
    get() = rules.count { it.access().let { access -> access.limited && !access.blocked } }
}

/** What an app may do, as the switches of the App Rule screen show it. */
data class Access(
    val wifi: Boolean = true,
    val mobile: Boolean = true,
    val skipExit: Boolean = false,
    val limited: Boolean = false,
    val sites: List<String> = emptyList(),
) {
  val blocked: Boolean
    get() = !wifi && !mobile

  /** The rule that says this, or null when it is what an app without a rule may do. */
  fun rule(app: String): AppRule? {
    val networks = if (wifi && mobile) null else Networks(wifi, mobile)
    return when {
      // Without a destination left the app is blocked, never opened.
      blocked && !limited || limited && sites.isEmpty() ->
          AppRule(app, "block", skipExit = skipExit)
      limited -> AppRule(app, "limit", sites, networks, skipExit)
      networks != null || skipExit -> AppRule(app, "allow", emptyList(), networks, skipExit)
      else -> null
    }
  }

  /** Opens one destination: to a blocked app, only that one. */
  fun allowing(site: String): Access =
      when {
        blocked && !limited ->
            copy(wifi = true, mobile = true, limited = true, sites = listOf(site))
        limited && site !in sites -> copy(sites = sites + site)
        else -> this
      }

  val summary: String
    get() {
      val network =
          when {
            blocked -> return "Blocked"
            wifi && mobile -> null
            wifi -> "Wi-Fi only"
            else -> "Mobile data only"
          }
      val destinations =
          when {
            !limited -> null
            sites.size == 1 -> "1 destination"
            else -> "${sites.size} destinations"
          }
      return listOfNotNull(network, destinations, if (skipExit) "Skips exit" else null)
          .joinToString(" · ")
          .ifEmpty { "Allowed" }
    }
}

fun AppRule?.access(): Access =
    when {
      this == null -> Access()
      mode == "block" -> Access(wifi = false, mobile = false, skipExit = skipExit)
      else ->
          Access(
              networks?.wifi ?: true,
              networks?.mobile ?: true,
              skipExit,
              mode == "limit",
              sites,
          )
    }

/** The document with one app's rule replaced, added or removed. */
fun List<AppRule>.with(app: String, access: Access): RuleDocument {
  val rule = access.rule(app)
  return RuleDocument(
      when {
        rule == null -> filter { it.app != app }
        any { it.app == app } -> map { if (it.app == app) rule else it }
        else -> this + rule
      }
  )
}

/** Whether the app's rule now opens what this attempt was blocked for. */
fun Attempt.opensNow(rule: AppRule?): Boolean {
  val access = rule.access()
  if (access.blocked || reason == "network" && !(access.wifi && access.mobile)) return false
  return !access.limited || access.sites.any { it == site || domain.endsWith(".$it") }
}

/** A connection change and its reason, kept on the device. */
@Serializable
data class Change(val at: Long, val kind: String, val network: String = "") {
  val title: String
    get() =
        when (kind) {
          ON -> "Connected"
          OFF -> "Turned Off"
          PAUSED -> "Paused"
          RESUMED -> "Resumed"
          EXIT_OFF -> "Exit Node Off"
          else -> "Exit Node On"
        }

  val reason: String
    get() =
        when (kind) {
          ON -> "You turned it on"
          OFF -> "You turned it off, so it stays off everywhere"
          PAUSED,
          EXIT_OFF -> "Because you are on $network, a trusted network"
          else ->
              if (network.isEmpty()) "You changed Pause At Home" else "Because you left $network"
        }

  companion object {
    const val ON = "on"
    const val OFF = "off"
    const val PAUSED = "paused"
    const val RESUMED = "resumed"
    const val EXIT_OFF = "exit-off"
    const val EXIT_ON = "exit-on"
    private const val LIMIT = 100

    /** Seconds in which a start that follows a resume is that resume, not the member's switch. */
    private const val SAME_START = 60

    /** Adds a change, most recent first, unless it only repeats the last one. */
    fun add(changes: List<Change>, change: Change): List<Change> {
      val last = changes.firstOrNull { it.kind != EXIT_OFF && it.kind != EXIT_ON }
      val repeats = last?.kind == change.kind && last.network == change.network
      val resuming = last?.kind == RESUMED && change.kind == ON && change.at - last.at < SAME_START
      return if (repeats || resuming) changes else (listOf(change) + changes).take(LIMIT)
    }
  }
}

/** The line under the connection's status on Home. */
fun MemberState.linkReason(now: Instant, zone: ZoneId): String {
  val last = changes.firstOrNull { it.kind != Change.EXIT_OFF && it.kind != Change.EXIT_ON }
  return when (link) {
    Link.NotJoined -> "This phone is on no private network"
    Link.Connecting -> "Reaching $networkLabel"
    Link.Paused ->
        if (last?.kind == Change.PAUSED) "On ${trusted.paused} since ${clock(last.at, now, zone)}"
        else "On ${trusted.paused}"
    Link.Off -> "It stays off until you turn it on, also after you leave a trusted network"
    Link.Connected ->
        when (last?.kind) {
          Change.RESUMED ->
              "Resumed ${clock(last.at, now, zone)} · " +
                  if (last.network.isEmpty()) "you changed Pause At Home"
                  else "you left ${last.network}"
          Change.ON -> "You turned it on ${clock(last.at, now, zone)}"
          else -> "To $networkLabel"
        }
  }
}

private val time = DateTimeFormatter.ofPattern("HH:mm", Locale.ENGLISH)
private val day = DateTimeFormatter.ofPattern("MMM d", Locale.ENGLISH)

/** 09:12 today, Yesterday 18:40, or Dec 17. */
fun clock(at: Long, now: Instant, zone: ZoneId): String {
  val then = Instant.ofEpochSecond(at).atZone(zone)
  val today: LocalDate = now.atZone(zone).toLocalDate()
  return when (then.toLocalDate()) {
    today -> time.format(then)
    today.minusDays(1) -> "Yesterday ${time.format(then)}"
    else -> day.format(then)
  }
}

fun isToday(at: Long, now: Instant, zone: ZoneId): Boolean =
    Instant.ofEpochSecond(at).atZone(zone).toLocalDate() == now.atZone(zone).toLocalDate()

/** One line of what a restore changes. */
data class Difference(val what: String, val from: String, val to: String)

@Serializable
data class BackupNetwork(
    @SerialName("control_url") val controlUrl: String = "",
    @SerialName("exit_node") val exitNode: String = "",
    @SerialName("exit_node_lan_access") val lanAccess: Boolean = false,
    @SerialName("accept_dns") val acceptDns: Boolean = false,
    @SerialName("accept_routes") val acceptRoutes: Boolean = false,
)

/** The parts of a backup file the restore sheet compares (docs/backup.md). */
@Serializable
data class BackupDocument(
    val created: String = "",
    val firewall: RuleDocument = RuleDocument(),
    val trusted: Trusted = Trusted(),
    val network: BackupNetwork = BackupNetwork(),
)

/** `Libtailscale.backupPreview`. */
@Serializable
data class RestorePreview(
    val current: BackupDocument,
    val backup: BackupDocument,
    val skipped: List<String> = emptyList(),
) {
  val differences: List<Difference>
    get() = buildList {
      fun compare(what: String, from: String, to: String, changed: Boolean = from != to) {
        if (changed) add(Difference(what, from, if (from == to) "$to, changed" else to))
      }
      fun onOff(on: Boolean) = if (on) "On" else "Off"
      compare(
          "App Rules",
          current.firewall.apps.size.toString(),
          backup.firewall.apps.size.toString(),
          current.firewall != backup.firewall,
      )
      fun names(networks: List<TrustedNetwork>) =
          networks.joinToString { it.name }.ifEmpty { "None" }
      compare(
          "Trusted Networks",
          names(current.trusted.networks),
          names(backup.trusted.networks),
          current.trusted.networks != backup.trusted.networks,
      )
      compare(
          "Pause At Home",
          onOff(current.trusted.enabled),
          onOff(backup.trusted.enabled),
      )
      fun home(trusted: Trusted) = if (trusted.exitOnly) "Exit Node Off" else "Pause"
      compare("At Home", home(current.trusted), home(backup.trusted))
      fun exit(network: BackupNetwork) =
          when (network.exitNode) {
            "" -> "None"
            "auto:any" -> "Automatic"
            else -> network.exitNode.substringBefore('.')
          }
      compare("Exit Node", exit(current.network), exit(backup.network))
      compare(
          "Local Network Access",
          onOff(current.network.lanAccess),
          onOff(backup.network.lanAccess),
      )
      compare("Network DNS", onOff(current.network.acceptDns), onOff(backup.network.acceptDns))
      compare(
          "Shared Subnets",
          onOff(current.network.acceptRoutes),
          onOff(backup.network.acceptRoutes),
      )
      fun server(url: String) = if (unencrypted(url)) "$url (not encrypted)" else url
      compare("Server", server(current.network.controlUrl), server(backup.network.controlUrl))
    }
}

/** An answer about one app from this phone's own rules and blocked attempts. */
data class Explanation(val app: AppInfo, val text: String, val attempt: Attempt?)

fun FirewallState.explain(query: String, exitInUse: Boolean): Explanation? {
  val words = query.lowercase(Locale.ENGLISH)
  val app =
      apps
          .filter { it.name.length > 2 && it.name.lowercase(Locale.ENGLISH) in words }
          .maxByOrNull { it.name.length } ?: return null
  val access = access(app.id)
  val attempts = attemptsOf(app.id)
  val rule =
      when {
        !on -> "The firewall is off, so ${app.name} may connect to anything."
        access.blocked -> "You blocked ${app.name} on both Wi-Fi and mobile data."
        access.limited ->
            "${app.name} is limited to ${access.sites.joinToString()}." +
                (if (access.wifi && access.mobile) ""
                else " It may use ${access.summary.substringBefore(" ·")}.")
        !access.wifi -> "${app.name} may use mobile data only."
        !access.mobile -> "${app.name} may use Wi-Fi only."
        else -> "${app.name} is allowed."
      }
  val route = if (access.skipExit && exitInUse) " It skips the exit node." else ""
  val last = attempts.maxByOrNull { it.last }
  val tried =
      when {
        last == null -> " No attempt was blocked this week."
        attempts.size == 1 ->
            " It tried ${last.target} ${times(last.count)} this week and was stopped."
        else ->
            " It was stopped ${times(attempts.sumOf { it.count })} this week, last at ${last.target}."
      }
  return Explanation(app, rule + route + tried, last?.takeUnless { it.opensNow(rule(app.id)) })
}

fun times(count: Long): String = if (count == 1L) "once" else "$count times"

fun tries(count: Long): String = if (count == 1L) "1 try" else "$count tries"

/** A server address as the member may type it, or null when it is none. */
fun serverUrl(text: String): String? {
  val trimmed = text.trim().trimEnd('/')
  val url = if ("://" in trimmed) trimmed else "https://$trimmed"
  val valid = Regex("^https?://[A-Za-z0-9.\\-_\\[\\]:]+(/[^\\s]*)?$")
  return url.takeIf { trimmed.isNotEmpty() && valid.matches(it) }
}

/** Whether a server is reached without encryption, so that anyone on the way can pose as it. */
fun unencrypted(url: String): Boolean = url.startsWith("http://", ignoreCase = true)

/** A device name as a DNS label, which is what the server keeps. */
fun hostName(text: String): String =
    text
        .trim()
        .lowercase(Locale.ENGLISH)
        .replace(Regex("['’]"), "")
        .replace(Regex("[^a-z0-9-]+"), "-")
        .trim('-')
        .take(63)

/** What the member typed as a rule's site: a domain, an address or a CIDR, or null. */
fun siteOf(text: String): String? {
  val site =
      text
          .trim()
          .lowercase(Locale.ENGLISH)
          .removePrefix("https://")
          .removePrefix("http://")
          .removePrefix("*.")
          .trimEnd('.')
  val v4 = Regex("^(\\d{1,3}\\.){3}\\d{1,3}(/\\d{1,2})?$")
  val v6 = Regex("^[0-9a-f:]*:[0-9a-f:.]*(/\\d{1,3})?$")
  val label = "[a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9_])?"
  val domain = site.substringBefore('/')
  return when {
    v4.matches(site) -> if ('/' in site) site else "$site/32"
    v6.matches(site) -> if ('/' in site) site else "$site/128"
    Regex("^($label\\.)+[a-z][a-z0-9-]*$").matches(domain) -> domain
    else -> null
  }
}
