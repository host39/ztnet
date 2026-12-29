// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.VpnService
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.withResumed
import com.tailscale.ipn.R
import com.tailscale.ipn.ui.model.Ipn
import com.tailscale.ipn.ui.notifier.Notifier
import com.tailscale.ipn.ui.view.InlineShareListSheet
import com.tailscale.ipn.ui.view.PromptForMissingPermissions
import com.tailscale.ipn.ui.view.TaildropBannerView
import com.tailscale.ipn.ui.viewModel.MainViewModel
import io.github.host39.ztnet.ui.AppRule
import io.github.host39.ztnet.ui.Here
import io.github.host39.ztnet.ui.Link
import io.github.host39.ztnet.ui.LocalPalette
import io.github.host39.ztnet.ui.MemberActions
import io.github.host39.ztnet.ui.MemberTheme
import io.github.host39.ztnet.ui.MemberUi
import io.github.host39.ztnet.ui.Now
import io.github.host39.ztnet.ui.ThemeChoice
import io.github.host39.ztnet.ui.Trusted
import io.github.host39.ztnet.ui.TrustedNetwork
import io.github.host39.ztnet.ui.Typefaces
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.delay

private const val REFRESH_MS = 2000L

private val typefaces =
    Typefaces(
        heading = FontFamily(Font(R.font.outfit_semibold, FontWeight.SemiBold)),
        text =
            FontFamily(
                Font(R.font.inter_regular, FontWeight.Normal),
                Font(R.font.inter_semibold, FontWeight.SemiBold),
            ),
        mono = FontFamily(Font(R.font.jetbrains_mono_medium, FontWeight.Medium)),
    )

/**
 * The member app (#9, #10): the screens of `ui` on this device, in place of upstream's MainView.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MemberApp(main: MainViewModel, onHealth: () -> Unit, onMoreSettings: () -> Unit) {
  val member = viewModel { MemberViewModel(main) }
  val state by member.state.collectAsStateWithLifecycle()
  val message by member.message.collectAsStateWithLifecycle()
  val context = LocalContext.current
  val lifecycle = LocalLifecycleOwner.current.lifecycle
  var now by remember { mutableStateOf(Now(Instant.now(), ZoneId.systemDefault())) }

  val consent =
      rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (it.resultCode == Activity.RESULT_OK) member.consentGiven() else member.consentRefused()
      }
  val saver =
      rememberLauncherForActivityResult(
          ActivityResultContracts.CreateDocument("application/json")
      ) {
        if (it != null) member.writeBackup(it)
      }
  val opener =
      rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) {
        if (it != null) member.readBackup(it)
      }
  val rulesSaver =
      rememberLauncherForActivityResult(
          ActivityResultContracts.CreateDocument("application/json")
      ) {
        if (it != null) member.exportFirewallRules(it)
      }
  val rulesOpener =
      rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) {
        if (it != null) member.importFirewallRules(it)
      }
  val located = remember { mutableStateOf<CompletableDeferred<Unit>?>(null) }
  val location =
      rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        located.value?.complete(Unit)
      }

  val actions = remember {
    object : MemberActions {
      override fun join(server: String?, token: String, device: String) =
          member.join(server, token, device)

      override fun useOnlyFirewall() = member.useOnlyFirewall()

      override fun checkAgain() = member.checkAgain()

      override fun cancelRequest() = member.signOut()

      override fun signInAgain() = member.signInAgain()

      override fun leave() = member.signOut()

      override fun rename(device: String) = member.rename(device)

      override fun connect(on: Boolean) = member.connect(on)

      override fun chooseExit(id: String?) = member.chooseExit(id)

      override fun measureExits() = member.measureExits()

      override fun setLanAccess(on: Boolean) = member.setLanAccess(on)

      override fun setUseDns(on: Boolean) = member.setUseDns(on)

      override fun setPauseOnTrusted(on: Boolean) = member.editTrusted { it.copy(enabled = on) }

      override fun setExitOnlyAtHome(on: Boolean) = member.editTrusted {
        it.copy(home = if (on) Trusted.HOME_EXIT else Trusted.HOME_PAUSE)
      }

      // Android gives the Wi-Fi name only with location; without it the member types a name.
      override suspend fun here(check: String?): Here {
        val permission = Manifest.permission.ACCESS_FINE_LOCATION
        if (context.checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) {
          val answer = CompletableDeferred<Unit>()
          located.value = answer
          location.launch(permission)
          answer.await()
        }
        return member.here(check)
      }

      override fun trust(network: TrustedNetwork) = member.trust(network)

      override fun distrust(name: String) = member.distrust(name)

      // Android asks for the foreground first, and for the background on its own.
      override fun allowNameInBackground() {
        val fine = Manifest.permission.ACCESS_FINE_LOCATION
        val granted = context.checkSelfPermission(fine) == PackageManager.PERMISSION_GRANTED
        location.launch(
            if (granted && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
              Manifest.permission.ACCESS_BACKGROUND_LOCATION
            } else {
              fine
            }
        )
      }

      override fun setFirewall(on: Boolean) = member.setFirewall(on)

      override fun saveFirewallRule(app: String, rule: AppRule?): Boolean =
          member.saveFirewallRule(app, rule)

      override fun exportFirewallRules() = rulesSaver.launch("zt-net-firewall-rules.json")

      override fun importFirewallRules() =
          rulesOpener.launch(arrayOf("application/json", "text/plain"))

      override suspend fun icon(app: String): ImageBitmap? = member.icon(app)

      override fun openVpnSettings() = context.open(Settings.ACTION_VPN_SETTINGS)

      override fun openHealth() = onHealth()

      override fun openMoreSettings() = onMoreSettings()

      override fun setHideHints(hide: Boolean) = member.setHideHints(hide)

      override fun setTheme(theme: ThemeChoice) = member.setTheme(theme)

      override fun setAccent(accent: Int) = member.setAccent(accent)

      override fun backUp() = saver.launch("ztnet-backup-${LocalDate.now()}.json")

      override fun pickBackup() = opener.launch(arrayOf("*/*"))

      override fun restore(file: String) = member.restore(file)

      override fun copy(text: String) = member.copy(text)
    }
  }

  LaunchedEffect(member) {
    lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
      member.loadApps()
      while (true) {
        now = Now(Instant.now(), ZoneId.systemDefault())
        member.refresh()
        delay(REFRESH_MS)
      }
    }
  }
  LaunchedEffect(member) {
    member.consentNeeded.collect { VpnService.prepare(context)?.let(consent::launch) }
  }

  // The backend runs but Android has no VPN for it, as after an approval: ask for it once.
  val backend by Notifier.state.collectAsStateWithLifecycle()
  val active by main.isVpnActive.collectAsStateWithLifecycle()
  val startVpn = backend == Ipn.State.Running && !active
  LaunchedEffect(startVpn) {
    if (startVpn) {
      delay(REFRESH_MS)
      lifecycle.withResumed { main.showVPNPermissionLauncherIfUnauthorized() }
    }
  }
  if (state.link == Link.Connected) PromptForMissingPermissions(main)

  BackHandler(enabled = member.nav.canGoBack, onBack = member.nav::back)

  MemberTheme(state.theme, state.accent, typefaces) {
    SystemBars(LocalPalette.current.dark)
    MemberUi(state, member.nav, actions, now, message, member::messageShown) {
      val pending by main.pendingTaildrop.pendingItems.collectAsStateWithLifecycle()
      if (pending.isNotEmpty()) TaildropBannerView(viewModel = main.pendingTaildrop)
    }
  }
  val listing by main.pendingTaildrop.isPresentingPendingItemsList.collectAsStateWithLifecycle()
  if (listing) {
    ModalBottomSheet(
        onDismissRequest = { main.pendingTaildrop.isPresentingPendingItemsList.value = false }
    ) {
      InlineShareListSheet(viewModel = main.pendingTaildrop)
    }
  }
}

/** Status and navigation bar icons that stay readable when the theme differs from the system's. */
@Composable
private fun SystemBars(dark: Boolean) {
  val window = LocalActivity.current?.window ?: return
  val view = LocalView.current
  DisposableEffect(dark) {
    val bars = WindowCompat.getInsetsController(window, view)
    val status = bars.isAppearanceLightStatusBars
    val navigation = bars.isAppearanceLightNavigationBars
    bars.isAppearanceLightStatusBars = !dark
    bars.isAppearanceLightNavigationBars = !dark
    onDispose {
      bars.isAppearanceLightStatusBars = status
      bars.isAppearanceLightNavigationBars = navigation
    }
  }
}

private fun Context.open(action: String) {
  try {
    startActivity(Intent(action))
  } catch (_: ActivityNotFoundException) {
    startActivity(Intent(Settings.ACTION_SETTINGS))
  }
}
