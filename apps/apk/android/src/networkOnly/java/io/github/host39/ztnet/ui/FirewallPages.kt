// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
@file:Suppress("UNUSED_PARAMETER")

package io.github.host39.ztnet.ui

import androidx.compose.runtime.Composable

// The shared navigation omits these routes in a build without a firewall.
@Composable fun FirewallScreen(state: MemberState, nav: Navigator, actions: MemberActions) {}

@Composable
fun RuleScreen(id: String, state: MemberState, nav: Navigator, actions: MemberActions, now: Now) {}

@Composable fun AddRuleSheet(state: MemberState, nav: Navigator, actions: MemberActions) {}

@Composable
fun AddSiteSheet(id: String, state: MemberState, actions: MemberActions, onClose: () -> Unit) {}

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
) {}

fun FirewallState.listed(): List<AppInfo> = emptyList()
