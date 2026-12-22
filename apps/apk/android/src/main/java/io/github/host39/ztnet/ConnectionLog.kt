// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet

import android.content.Context
import android.util.AtomicFile
import com.tailscale.ipn.util.TSLog
import io.github.host39.ztnet.ui.Change
import java.io.File
import java.io.FileNotFoundException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.Json

/** The connection changes that Home and Activity explain. They stay on the device. */
object ConnectionLog {
  private const val TAG = "ConnectionLog"

  private var loaded = false
  private val _changes = MutableStateFlow<List<Change>>(emptyList())
  val changes: StateFlow<List<Change>> = _changes

  @Synchronized
  fun load(context: Context) {
    if (loaded) return
    loaded = true
    try {
      _changes.value = Json.decodeFromString(file(context).readFully().decodeToString())
    } catch (_: FileNotFoundException) {
      // Nothing changed yet.
    } catch (e: Exception) {
      TSLog.e(TAG, "Reading the connection changes failed: $e")
    }
  }

  @Synchronized
  fun add(context: Context, kind: String, network: String = "") {
    load(context)
    val change = Change(System.currentTimeMillis() / 1000, kind, network)
    val changes = Change.add(_changes.value, change)
    if (changes === _changes.value) return
    _changes.value = changes
    val file = file(context)
    try {
      val out = file.startWrite()
      try {
        out.write(Json.encodeToString(changes).toByteArray())
        file.finishWrite(out)
      } catch (e: Exception) {
        file.failWrite(out)
        throw e
      }
    } catch (e: Exception) {
      TSLog.e(TAG, "Saving the connection changes failed: $e")
    }
  }

  private fun file(context: Context) =
      AtomicFile(File(TrustedNetworks.dir(context), "changes.json"))
}
