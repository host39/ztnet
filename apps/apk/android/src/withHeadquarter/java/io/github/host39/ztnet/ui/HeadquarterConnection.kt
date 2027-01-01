// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import android.content.Context
import android.content.pm.PackageManager
import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.host39.headquarter.Agent
import java.net.URI
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal val hasHeadquarterAgent = true
private const val STANDALONE = "com.host39.headquarter"
private const val DEVICE_PORT = 3443

private sealed interface Connection {
  data object NotEnrolled : Connection

  data object Unavailable : Connection

  data class Enrolled(
      val hub: String,
      val state: String,
      val reportedAt: Long,
      val shared: List<String>?,
  ) : Connection
}

private fun Agent.connection(): Connection {
  val answer = status()
  val enrolled =
      answer.optJSONObject("ok")
          ?: return if (answer.optString("error") == "Not enrolled") Connection.NotEnrolled
          else Connection.Unavailable
  if (!enrolled.optBoolean("enrolled")) return Connection.NotEnrolled
  val shared = policy().optJSONObject("ok")?.optJSONArray("shared")
  val report = lastReport()
  val state =
      when {
        report.reason == "removed" -> "Removed by the server"
        report.reason != null -> "Could not report"
        report.state == "active" -> "Connected"
        report.state == "pending" -> "Waiting for approval"
        else -> "Waiting for the first report"
      }
  return Connection.Enrolled(
      enrolled.optString("hub"),
      state,
      report.reportedAt,
      shared?.let { values ->
        List(values.length()) { values.optString(it) }.filter(String::isNotBlank)
      },
  )
}

private fun hubAddress(input: String): String? {
  val address = runCatching { URI("https://" + input.trim()) }.getOrNull() ?: return null
  val host = address.host ?: return null
  if (
      address.userInfo != null ||
          address.path.isNotEmpty() ||
          address.query != null ||
          address.fragment != null ||
          (address.port != -1 && address.port !in 1..65535)
  )
      return null
  return "$host:${if (address.port == -1) DEVICE_PORT else address.port}"
}

private fun standaloneInstalled(context: Context): Boolean =
    try {
      context.packageManager.getApplicationInfo(STANDALONE, 0)
      true
    } catch (_: PackageManager.NameNotFoundException) {
      false
    }

@Composable
internal fun HeadquarterConnection() {
  val context = LocalContext.current.applicationContext
  val agent = remember(context) { Agent(context) }
  val scope = rememberCoroutineScope()
  var standalone by remember(context) { mutableStateOf(standaloneInstalled(context)) }
  var connection by remember { mutableStateOf<Connection?>(null) }
  var busy by remember { mutableStateOf(false) }
  var hub by remember { mutableStateOf("") }
  var code by remember { mutableStateOf("") }
  var problem by remember { mutableStateOf("") }
  var confirmingDisconnect by remember { mutableStateOf(false) }

  suspend fun refresh(action: (() -> Boolean)? = null, failure: String = "") {
    busy = true
    problem = ""
    try {
      val (changed, state) =
          withContext(Dispatchers.IO) {
            (action?.invoke() ?: true) to agent.connection()
          }
      connection = state
      if (!changed) problem = failure
    } catch (cancelled: CancellationException) {
      throw cancelled
    } catch (_: Exception) {
      connection = Connection.Unavailable
      problem = failure
    } finally {
      busy = false
    }
  }

  LaunchedEffect(agent) { refresh() }
  LifecycleResumeEffect(context) {
    standalone = standaloneInstalled(context)
    onPauseOrDispose {}
  }
  Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
    Words("Headquarter Connection", Look.note)
    Card {
      Column(
          Modifier.padding(14.dp),
          verticalArrangement = Arrangement.spacedBy(10.dp),
      ) {
        if (standalone) {
          Note(
              "The standalone Headquarter app is installed. Connect from one app to avoid reporting twice."
          )
        }
        when (val state = connection) {
          null -> Note("Checking Headquarter")
          Connection.Unavailable -> {
            Note("Could not read the Headquarter connection.")
            Press("Try Again", { scope.launch { refresh() } }, enabled = !busy)
          }
          Connection.NotEnrolled -> {
            Note(
                "A read-only connection can share device details, health, and network information allowed by this phone and your hub. Reporting continues while the VPN is off."
            )
            Field("Headquarter Address", hub, { hub = it }, type = KeyboardType.Uri)
            Field("Enrollment Code", code, { code = it }, secret = true)
            Press(
                "Connect To Headquarter",
                {
                  val address = hubAddress(hub)
                  if (address == null) {
                    problem = "Enter the Headquarter device address, such as hub.example.com:3443."
                  } else {
                    val token = code.trim()
                    code = ""
                    scope.launch {
                      refresh(
                          {
                            val enrolled =
                                agent.enroll(address, token, JSONObject().put("read_only", true))
                            if (enrolled.has("ok")) agent.reportNow()
                            enrolled.has("ok")
                          },
                          "Could not enroll. Check the address and request a new enrollment code if needed.",
                      )
                    }
                  }
                },
                Modifier.fillMaxWidth(),
                Kind.Primary,
                enabled = !busy && hub.isNotBlank() && code.isNotBlank(),
            )
          }
          is Connection.Enrolled -> {
            Words(state.state, Look.label)
            if (state.hub.isNotBlank()) Note(state.hub)
            if (state.reportedAt > 0) {
              val lastReport = DateUtils.getRelativeTimeSpanString(state.reportedAt)
              Note("Last report $lastReport")
            }
            val shared = state.shared
            when {
              shared == null -> Note("Could not read the fields currently shared.")
              shared.isEmpty() -> Note("No fields are currently shared.")
              else -> {
                Words("Shared Fields", Look.label)
                Note(shared.joinToString())
              }
            }
            if (confirmingDisconnect) {
              Note(
                  "Disconnecting stops reports from this app. The hub keeps the device record, and you will need a new enrollment code to connect again."
              )
              Press(
                  "Disconnect",
                  {
                    confirmingDisconnect = false
                    scope.launch {
                      refresh({ agent.disconnect().has("ok") }, "Could not disconnect Headquarter.")
                    }
                  },
                  kind = Kind.Danger,
                  enabled = !busy,
              )
              Press("Cancel", { confirmingDisconnect = false })
            } else {
              Press("Refresh", { scope.launch { refresh() } }, enabled = !busy)
              Press("Disconnect Headquarter", { confirmingDisconnect = true }, enabled = !busy)
            }
          }
        }
        if (problem.isNotEmpty()) Note(problem, color = Look.colors.danger)
      }
    }
  }
}
