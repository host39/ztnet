// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.net.VpnService
import android.os.Build
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.edit
import androidx.core.graphics.drawable.toBitmap
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.tailscale.ipn.App
import com.tailscale.ipn.IPNService
import com.tailscale.ipn.UninitializedApp
import com.tailscale.ipn.mdm.MDMSettings
import com.tailscale.ipn.mdm.ShowHide
import com.tailscale.ipn.ui.localapi.Client
import com.tailscale.ipn.ui.model.Ipn
import com.tailscale.ipn.ui.notifier.Notifier
import com.tailscale.ipn.ui.util.InstalledAppsManager
import com.tailscale.ipn.ui.util.set
import com.tailscale.ipn.ui.viewModel.MainViewModel
import com.tailscale.ipn.util.TSLog
import io.github.host39.ztnet.ui.AppInfo
import io.github.host39.ztnet.ui.AppRule
import io.github.host39.ztnet.ui.Attempt
import io.github.host39.ztnet.ui.ExitOption
import io.github.host39.ztnet.ui.FirewallState
import io.github.host39.ztnet.ui.Here
import io.github.host39.ztnet.ui.Link
import io.github.host39.ztnet.ui.MemberState
import io.github.host39.ztnet.ui.Navigator
import io.github.host39.ztnet.ui.Over
import io.github.host39.ztnet.ui.Phase
import io.github.host39.ztnet.ui.RestorePreview
import io.github.host39.ztnet.ui.RuleDocument
import io.github.host39.ztnet.ui.Tab
import io.github.host39.ztnet.ui.ThemeChoice
import io.github.host39.ztnet.ui.Trusted
import io.github.host39.ztnet.ui.TrustedNetwork
import io.github.host39.ztnet.ui.hostName
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import libtailscale.Libtailscale
import org.json.JSONObject

/**
 * Connects the member's screens to upstream's client, the firewall and trusted networks. What needs
 * the activity (consent, permissions, files, system settings) is in [MemberApp].
 */
class MemberViewModel(private val main: MainViewModel) : ViewModel() {
  /** `Firewall.status`. */
  @Serializable
  private data class Status(
      val supported: Boolean = false,
      val on: Boolean = true,
      val mode: String = "off",
      val error: String = "",
      val vpnError: String = "",
      val damaged: Boolean = false,
      @SerialName("isAlwaysOn") val alwaysOn: Boolean? = null,
      @SerialName("isLockdownEnabled") val lockdown: Boolean? = null,
  )

  /** What only this app knows or has to ask for, beside upstream's flows. */
  private data class Local(
      val firewall: FirewallState = FirewallState(supported = Firewall.supported),
      val trusted: Trusted = Trusted(),
      val nameInBackground: Boolean = true,
      val latency: Map<String, Int> = emptyMap(),
      /** Whether an account is saved on the device; null until read. */
      val signedIn: Boolean? = null,
      val joining: Boolean = false,
      val requestedAt: Long = 0,
      val firewallOnly: Boolean = false,
      val theme: ThemeChoice = ThemeChoice.System,
      val accent: Int = 0,
      val hideHints: Boolean = false,
  )

  val nav = Navigator()

  private val app = App.get()
  private val saved = app.getSharedPreferences("ztnet-ui", Context.MODE_PRIVATE)
  private val json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
    explicitNulls = false
  }
  private val changing = Mutex()
  private val icons = ConcurrentHashMap<String, ImageBitmap>()

  private val local =
      MutableStateFlow(
          Local(
              requestedAt = saved.getLong(REQUESTED_AT, 0),
              firewallOnly = Firewall.supported && saved.getBoolean(FIREWALL_ONLY, false),
              theme =
                  ThemeChoice.entries.find { it.name == saved.getString(THEME, null) }
                      ?: ThemeChoice.System,
              accent = saved.getInt(ACCENT, 0),
              hideHints = saved.getBoolean(HIDE_HINTS, false),
          )
      )

  private val _state = MutableStateFlow(MemberState(theme = local.value.theme))
  val state: StateFlow<MemberState> = _state

  private val _message = MutableStateFlow<String?>(null)
  val message: StateFlow<String?> = _message

  /** The firewall has rules but Android has not let this app run a VPN yet. */
  private val _consentNeeded = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
  val consentNeeded: SharedFlow<Unit> = _consentNeeded

  // Closing the VPN service overwrites the backend's state with Stopping, also while signed out.
  private var backend = Ipn.State.NoState

  init {
    viewModelScope.launch {
      merge(
              Notifier.state,
              Notifier.prefs,
              Notifier.netmap,
              main.loggedInUser,
              main.showExpiry,
              main.healthIcon,
              main.isVpnActive,
              IPNService.vpnPermissionRevoked,
              MDMSettings.forceEnabled.flow,
              MDMSettings.exitNodeID.flow,
              MDMSettings.exitNodesPicker.flow,
              ConnectionLog.changes,
              local,
          )
          .collect { publish() }
    }
    viewModelScope.launch { Notifier.state.collect(::onBackendState) }
    // Where the exit node is off at home, a newly chosen one goes off too.
    viewModelScope.launch {
      Notifier.prefs
          .map { it?.activeExitNodeID }
          .distinctUntilChanged()
          .collect { if (it != null) TrustedNetworks.evaluateSoon(app) }
    }
  }

  private fun onBackendState(state: Ipn.State) {
    when (state) {
      Ipn.State.Stopping -> if (backend > Ipn.State.NeedsMachineAuth) backend = state
      else -> backend = state
    }
    if (backend == Ipn.State.NoState) readBackend()
    if (state == Ipn.State.NeedsMachineAuth && local.value.requestedAt == 0L) requested(true)
    if (state in Ipn.State.Stopped..Ipn.State.Running) {
      requested(false)
      if (local.value.firewallOnly) setFirewallOnly(false)
    }
    if (state in Ipn.State.NeedsMachineAuth..Ipn.State.Running) {
      local.update { it.copy(joining = false) }
    }
    publish()
  }

  /**
   * Asks the backend, when the notifier has only Stopping, and whether there is an account, because
   * the backend stays in NoState until the server answers, which it never does offline.
   */
  private fun readBackend() {
    val client = Client(viewModelScope)
    client.currentProfile { result ->
      val signedIn = result.getOrNull()?.ID?.isNotEmpty() == true
      local.update { it.copy(signedIn = signedIn) }
    }
    client.status { result ->
      val name = result.getOrNull()?.BackendState
      val state = Ipn.State.entries.find { it.name == name } ?: Ipn.State.NoState
      if (backend == Ipn.State.NoState && state != Ipn.State.NoState) onBackendState(state)
    }
  }

  private fun publish() {
    val local = local.value
    val prefs = Notifier.prefs.value
    val netmap = Notifier.netmap.value
    val self = netmap?.SelfNode
    val profile = main.loggedInUser.value
    val name = self?.nameWithoutTrailingDot.orEmpty()
    val unanswered = backend == Ipn.State.NoState
    val joined = backend > Ipn.State.NeedsMachineAuth || unanswered && local.signedIn == true
    val control = prefs?.ControlURL.orEmpty()
    val exitOff = local.trusted.exitOnly && local.trusted.paused.isNotEmpty()
    _state.value =
        MemberState(
            phase =
                when {
                  unanswered && local.signedIn == null -> Phase.Loading
                  backend == Ipn.State.NeedsMachineAuth -> Phase.Waiting
                  joined || Firewall.supported && local.firewallOnly && local.requestedAt == 0L ->
                      Phase.Ready
                  local.requestedAt > 0 -> Phase.Waiting
                  else -> Phase.Join
                },
            link =
                when {
                  !joined -> Link.NotJoined
                  backend == Ipn.State.Running && main.isVpnActive.value -> Link.Connected
                  !local.trusted.exitOnly && local.trusted.paused.isNotEmpty() -> Link.Paused
                  backend == Ipn.State.Starting || unanswered -> Link.Connecting
                  else -> Link.Off
                },
            network = profile?.NetworkProfile?.tailnetNameForDisplay().orEmpty(),
            server = control.ifEmpty { HOSTED },
            selfHosted =
                control.isEmpty() || Uri.parse(control).host?.endsWith("tailscale.com") != true,
            member =
                profile?.UserProfile?.let { it.DisplayName.ifEmpty { it.LoginName } }.orEmpty(),
            device = name.substringBefore('.').ifEmpty { hostName(app.getDeviceName()) },
            ipv4 = self?.primaryIPv4Address.orEmpty(),
            ipv6 = self?.primaryIPv6Address.orEmpty(),
            joining = local.joining,
            requestedAt = local.requestedAt,
            switchLocked = MDMSettings.forceEnabled.flow.value.value,
            keyExpires = main.showExpiry.value,
            healthWarnings = if (main.healthIcon.value == null || !joined) 0 else 1,
            exitNode = prefs?.activeExitNodeID ?: if (exitOff) prefs?.selectedExitNodeID else null,
            exitNodes =
                netmap
                    ?.Peers
                    .orEmpty()
                    .filter { it.isExitNode && !it.isMullvadNode }
                    .map {
                      ExitOption(
                          it.StableID,
                          it.displayName.substringBefore('.'),
                          "",
                          it.Online == true,
                          local.latency[it.StableID],
                      )
                    }
                    .sortedWith(compareBy({ !it.online }, { it.name })),
            exitLocked =
                MDMSettings.exitNodesPicker.flow.value.value != ShowHide.Show ||
                    MDMSettings.exitNodeID.flow.value.value != null,
            lanAccess = prefs?.ExitNodeAllowLANAccess ?: true,
            useDns = prefs?.CorpDNS ?: true,
            dnsSuffix = name.substringAfter('.', ""),
            trusted = local.trusted,
            nameInBackground = local.nameInBackground,
            firewall = local.firewall,
            changes = ConnectionLog.changes.value,
            theme = local.theme,
            accent = local.accent,
            hideHints = local.hideHints,
            vpnRevoked = IPNService.vpnPermissionRevoked.value ?: Firewall.wasRevoked(app),
        )
  }

  /** Reads what has no flow of its own: the firewall, its attempts and the trusted networks. */
  suspend fun refresh() =
      withContext(Dispatchers.IO) {
        try {
          read()
        } catch (e: Exception) {
          TSLog.e(TAG, "Reading the device's state failed: $e")
        }
      }

  private fun read() {
    Firewall.init(app)
    ConnectionLog.load(app)
    val status: Status = json.decodeFromString(Firewall.status())
    // A saved document that does not load has no rules to read; the status says why.
    val loaded = status.supported && status.error.isEmpty()
    val rules = if (loaded) rules() else RuleDocument()
    val attempts: List<Attempt> =
        if (loaded) json.decodeFromString(Libtailscale.firewallActivity()) else emptyList()
    // A list that cannot be read must not hide the firewall.
    val trusted = runCatching { TrustedNetworks.status(app) }.getOrNull()
    local.update {
      it.copy(
          firewall =
              it.firewall.copy(
                  supported = status.supported,
                  on = status.on,
                  active = status.mode != "off",
                  alwaysOn = status.alwaysOn,
                  lockdown = status.lockdown,
                  error = status.error,
                  vpnError = status.vpnError,
                  damaged = status.damaged,
                  rules = rules.apps,
                  attempts = attempts,
              ),
          trusted = trusted ?: it.trusted,
          nameInBackground = nameInBackground(),
      )
    }
  }

  private fun rules(): RuleDocument = json.decodeFromString(Libtailscale.firewallRules())

  suspend fun loadApps() =
      withContext(Dispatchers.IO) {
        if (!Firewall.supported) return@withContext
        // Android keeps the flag when an app of the system image is updated.
        val system =
            app.packageManager
                .getInstalledApplications(0)
                .filter { it.flags and ApplicationInfo.FLAG_SYSTEM != 0 }
                .map { it.packageName }
                .toSet()
        val apps =
            InstalledAppsManager(app.packageManager).fetchInstalledApps().map {
              AppInfo(it.packageName, it.name, it.packageName in system)
            }
        local.update { it.copy(firewall = it.firewall.copy(apps = apps)) }
      }

  private fun nameInBackground(): Boolean {
    val permission =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
          Manifest.permission.ACCESS_BACKGROUND_LOCATION
        } else {
          Manifest.permission.ACCESS_FINE_LOCATION
        }
    return app.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
  }

  fun messageShown() {
    _message.value = null
  }

  private fun failed(error: Throwable) {
    _message.value =
        error.message?.replaceFirstChar { it.uppercase() } ?: "That did not work. Try again."
  }

  /** Runs one change after the other, then shows the device as it is. */
  private fun change(work: () -> Unit) {
    viewModelScope.launch {
      try {
        changing.withLock { withContext(Dispatchers.IO) { work() } }
      } catch (e: Exception) {
        failed(e)
      }
      refresh()
    }
  }

  private fun editPrefs(edit: Ipn.MaskedPrefs.() -> Unit) {
    Client(viewModelScope).editPrefs(Ipn.MaskedPrefs().apply(edit)) { it.onFailure(::failed) }
  }

  fun join(server: String?, token: String, device: String) {
    val prefs =
        Ipn.MaskedPrefs().apply {
          ControlURL = server ?: HOSTED
          Hostname = device
        }
    if (token.isEmpty()) requested(true) else local.update { it.copy(joining = true) }
    main.login(prefs, token.ifEmpty { null }) { result ->
      result.onFailure {
        requested(false)
        local.update { it.copy(joining = false) }
        failed(it)
      }
    }
    if (token.isEmpty()) return
    viewModelScope.launch {
      delay(JOIN_TIMEOUT_MS)
      if (!local.value.joining) return@launch
      local.update { it.copy(joining = false) }
      _message.value =
          Notifier.health.value?.Warnings?.get("login-state")?.Text?.ifEmpty { null }
              ?: "The server did not let this phone in. Check its address and the token."
    }
  }

  private fun requested(yes: Boolean) {
    val at = if (yes) System.currentTimeMillis() / 1000 else 0
    if (at == local.value.requestedAt) return
    saved.edit { putLong(REQUESTED_AT, at) }
    local.update { it.copy(requestedAt = at) }
  }

  fun useOnlyFirewall() = setFirewallOnly(true)

  private fun setFirewallOnly(on: Boolean) {
    saved.edit { putBoolean(FIREWALL_ONLY, on) }
    local.update { it.copy(firewallOnly = on) }
    if (on) nav.open(Tab.Firewall) else nav.home()
  }

  fun checkAgain() {
    if (backend == Ipn.State.NeedsLogin) {
      // Opens the server's sign-in page again.
      Client(viewModelScope).startLoginInteractive { it.onFailure(::failed) }
    } else {
      _message.value = "Your administrator has not approved this phone yet"
    }
  }

  fun signOut() {
    Client(viewModelScope).logout { it.onFailure(::failed) }
    Notifier.browseToURL.set(null)
    requested(false)
    nav.home()
  }

  fun signInAgain() = main.login()

  fun rename(device: String) = editPrefs { Hostname = device }

  fun connect(on: Boolean) {
    when {
      on -> main.showVPNPermissionLauncherIfUnauthorized()
      // Only the tunnel stops; the VPN service stays for the firewall.
      Firewall.enabled() -> {
        TrustedNetworks.onMemberSwitch(app, false)
        app.setWantRunning(false)
      }
      else -> UninitializedApp.get().stopVPN()
    }
  }

  fun chooseExit(id: String?) = editPrefs { ExitNodeID = id.orEmpty() }

  fun measureExits() {
    val exits = Notifier.netmap.value?.Peers.orEmpty().filter { it.isExitNode && !it.isMullvadNode }
    for (exit in exits.filter { it.Online == true }) {
      Client(viewModelScope).ping(exit) { result ->
        result.onSuccess { ping ->
          if (ping.Err.isNotEmpty()) return@onSuccess
          val ms = (ping.LatencySeconds * 1000).toInt().coerceAtLeast(1)
          local.update { it.copy(latency = it.latency + (exit.StableID to ms)) }
        }
      }
    }
  }

  fun setLanAccess(on: Boolean) = editPrefs { ExitNodeAllowLANAccess = on }

  fun setUseDns(on: Boolean) = editPrefs { CorpDNS = on }

  fun editTrusted(edit: (Trusted) -> Trusted) = change {
    val config = edit(TrustedNetworks.status(app)).copy(paused = "")
    TrustedNetworks.save(app, json.encodeToString(config))
  }

  fun trust(network: TrustedNetwork) = editTrusted { trusted ->
    trusted.copy(networks = trusted.networks.filter { it.name != network.name } + network)
  }

  fun distrust(name: String) = editTrusted { trusted ->
    trusted.copy(networks = trusted.networks.filter { it.name != name })
  }

  suspend fun here(check: String?): Here =
      withContext(Dispatchers.IO) {
        val here = JSONObject(TrustedNetworks.here(app))
        val target = check ?: here.getString("check")
        val ssid = here.getString("ssid")
        when {
          here.getString("network") != "local" ->
              Here(ssid, target, "", "Connect to the Wi-Fi network first")
          target.isEmpty() -> Here(ssid, target, "", "This network names no router")
          else ->
              try {
                Here(ssid, target, TrustedNetworks.pin(app, target))
              } catch (_: Exception) {
                Here(
                    ssid,
                    target,
                    "",
                    "$target does not answer over HTTPS. Enter another device on this network that does, such as nas:443.",
                )
              }
        }
      }

  fun setFirewall(on: Boolean) = change {
    check(Firewall.supported) { "Firewall Rules Are Available in ZTNET Full." }
    if (on && rules().apps.isEmpty()) {
      _message.value = "Add a Rule to Turn On the Firewall."
      return@change
    }
    Libtailscale.firewallSetOn(on)
    applyFirewall()
  }

  fun saveFirewallRule(id: String, rule: AppRule?): Boolean {
    if (!Firewall.supported) return false
    return try {
      val current = rules().apps
      val apps =
          when {
            rule == null -> current.filterNot { it.app == id }
            current.any { it.app == id } -> current.map { if (it.app == id) rule else it }
            else -> current + rule
          }
      Libtailscale.firewallSetRules(json.encodeToString(RuleDocument(apps)))
      change(::applyFirewall)
      true
    } catch (e: Exception) {
      failed(e)
      false
    }
  }

  @Serializable private data class FirewallBackup(val version: Int, val rules: JsonObject)

  fun exportFirewallRules(to: Uri) = change {
    check(Firewall.supported) { "Firewall Rules Are Available in ZTNET Full." }
    val rules = Json.parseToJsonElement(Libtailscale.firewallRules()).jsonObject
    val out = app.contentResolver.openOutputStream(to, "wt") ?: error("The file cannot be written")
    out.use { it.write(json.encodeToString(FirewallBackup(1, rules)).toByteArray()) }
    _message.value = "Firewall Rules Exported"
  }

  fun importFirewallRules(from: Uri) = change {
    check(Firewall.supported) { "Firewall Rules Are Available in ZTNET Full." }
    val input = app.contentResolver.openInputStream(from) ?: error("The file cannot be read")
    val file = input.use { it.readBytes(BACKUP_LIMIT) }.decodeToString()
    val backup = Json.decodeFromString<FirewallBackup>(file)
    require(backup.version == 1) { "Unsupported Firewall Backup Version" }
    require(backup.rules["apps"] is JsonArray) { "The Backup Must Include an App List." }
    Libtailscale.firewallSetRules(backup.rules.toString())
    applyFirewall()
    _message.value = "Firewall Rules Imported"
  }

  /**
   * Runs the VPN service when there are rules to enforce, and not only for a firewall that is off.
   */
  private fun applyFirewall() {
    if (!Firewall.supported) return
    val running = json.decodeFromString<Status>(Firewall.status()).mode != "off"
    when {
      !Firewall.enabled() -> Firewall.stop(app)
      running -> {}
      VpnService.prepare(app) == null -> Firewall.start(app)
      else -> _consentNeeded.tryEmit(Unit)
    }
  }

  fun consentGiven() {
    UninitializedApp.get().getAppScopedViewModel().setVpnPrepared(true)
    change(::applyFirewall)
  }

  fun consentRefused() {
    _message.value = "Without VPN permission Android does not let ZTNET enforce your rules"
  }

  suspend fun icon(id: String): ImageBitmap? =
      icons[id]
          ?: withContext(Dispatchers.IO) {
            try {
              val icon = app.packageManager.getApplicationIcon(id).toBitmap(ICON_PX, ICON_PX)
              icon.asImageBitmap().also { icons[id] = it }
            } catch (_: PackageManager.NameNotFoundException) {
              null
            }
          }

  fun setHideHints(hide: Boolean) {
    saved.edit { putBoolean(HIDE_HINTS, hide) }
    local.update { it.copy(hideHints = hide) }
  }

  fun setTheme(theme: ThemeChoice) {
    saved.edit { putString(THEME, theme.name) }
    local.update { it.copy(theme = theme) }
  }

  fun setAccent(accent: Int) {
    saved.edit { putInt(ACCENT, accent) }
    local.update { it.copy(accent = accent) }
  }

  fun writeBackup(to: Uri) = change {
    val backup = Libtailscale.backupCreate(app.getLibtailscaleApp(), TrustedNetworks.dir(app))
    val out = app.contentResolver.openOutputStream(to, "wt") ?: error("The file cannot be written")
    out.use { it.write(backup.toByteArray()) }
    _message.value = "Backed up"
  }

  fun readBackup(from: Uri) {
    viewModelScope.launch {
      try {
        nav.over =
            withContext(Dispatchers.IO) {
              val input =
                  app.contentResolver.openInputStream(from) ?: error("The file cannot be read")
              val file = input.use { it.readBytes(BACKUP_LIMIT) }.decodeToString()
              val preview =
                  Libtailscale.backupPreview(
                      app.getLibtailscaleApp(),
                      TrustedNetworks.dir(app),
                      file,
                  )
              Over.Restore(file, json.decodeFromString<RestorePreview>(preview))
            }
      } catch (e: Exception) {
        failed(e)
      }
    }
  }

  private fun InputStream.readBytes(limit: Int): ByteArray {
    val out = ByteArrayOutputStream()
    val buffer = ByteArray(8192)
    while (true) {
      val count = read(buffer)
      if (count < 0) return out.toByteArray()
      out.write(buffer, 0, count)
      check(out.size() <= limit) { "This file is too large to be a ZTNET backup" }
    }
  }

  fun restore(file: String) = change {
    Libtailscale.backupRestore(app.getLibtailscaleApp(), TrustedNetworks.dir(app), file)
    TrustedNetworks.evaluateSoon(app)
    applyFirewall()
    _message.value = "Restored"
  }

  fun copy(text: String) {
    app.getSystemService(ClipboardManager::class.java)
        .setPrimaryClip(ClipData.newPlainText("ZTNET", text))
    // From Android 13 the system says so itself.
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) _message.value = "Copied"
  }

  private companion object {
    const val TAG = "MemberViewModel"
    const val HOSTED = "https://controlplane.tailscale.com"
    const val JOIN_TIMEOUT_MS = 30_000L
    const val ICON_PX = 96
    const val BACKUP_LIMIT = 1024 * 1024
    const val REQUESTED_AT = "requested-at"
    const val FIREWALL_ONLY = "firewall-only"
    const val THEME = "theme"
    const val ACCENT = "accent"
    const val HIDE_HINTS = "hide-hints"
  }
}
