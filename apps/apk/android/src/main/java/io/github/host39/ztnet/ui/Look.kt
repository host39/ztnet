// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** The member UI's colours (#17). */
@Immutable
data class Palette(
    val dark: Boolean,
    val background: Color,
    val card: Color,
    val inset: Color,
    val bar: Color,
    val border: Color,
    val text: Color,
    val muted: Color,
    val accent: Color,
    val onAccent: Color,
    val good: Color,
    val goodTint: Color,
    val warning: Color,
    val warningTint: Color,
    val danger: Color,
    val dangerTint: Color,
    val quiet: Color,
    val quietTint: Color,
    val off: Color,
) {
  val accentTint: Color
    get() = accent.copy(alpha = if (dark) 0.24f else 0.15f).compositeOver(card)

  val accentText: Color
    get() = if (dark) accent else Color.Black.copy(alpha = 0.18f).compositeOver(accent)
}

/** The accent colours a member can choose, for light and dark. */
val accents =
    listOf(
        Triple("Blue", Color(0xFF3D6782), Color(0xFF8DB9D4)),
        Triple("Green", Color(0xFF2F6B4C), Color(0xFF86C3A0)),
        Triple("Terracotta", Color(0xFFA54F2E), Color(0xFFE79A78)),
        Triple("Purple", Color(0xFF6A4B80), Color(0xFFC0A0D6)),
        Triple("Slate", Color(0xFF3D4852), Color(0xFFB4C0CA)),
    )

private fun lightPalette(accent: Color) =
    Palette(
        dark = false,
        background = Color(0xFFF7F5F0),
        card = Color.White,
        inset = Color(0xFFF7F5F0),
        bar = Color(0xFFEFEBE4),
        border = Color(0xFFDCE3E8),
        text = Color(0xFF23303A),
        muted = Color(0xFF5B6670),
        accent = accent,
        onAccent = Color.White,
        good = Color(0xFF2F5F45),
        goodTint = Color(0xFFE8F1EC),
        warning = Color(0xFF7A4F08),
        warningTint = Color(0xFFF6EEDD),
        danger = Color(0xFFA11F15),
        dangerTint = Color(0xFFFBEAE8),
        quiet = Color(0xFF4D5862),
        quietTint = Color(0xFFEEF1F3),
        off = Color(0xFFB6C1C9),
    )

private fun darkPalette(accent: Color) =
    Palette(
        dark = true,
        background = Color(0xFF14191D),
        card = Color(0xFF1D2429),
        inset = Color(0xFF161C20),
        bar = Color(0xFF191F24),
        border = Color(0xFF313C44),
        text = Color(0xFFE8EDF0),
        muted = Color(0xFFA3B0B9),
        accent = accent,
        onAccent = Color(0xFF14191D),
        good = Color(0xFF94CBAA),
        goodTint = Color(0xFF20352A),
        warning = Color(0xFFE5BE76),
        warningTint = Color(0xFF3A2F1B),
        danger = Color(0xFFF2A29A),
        dangerTint = Color(0xFF432422),
        quiet = Color(0xFFB4C0CA),
        quietTint = Color(0xFF2A343B),
        off = Color(0xFF56636D),
    )

/** Outfit for headings, Inter for text and JetBrains Mono for addresses and names. */
@Immutable data class Typefaces(val heading: FontFamily, val text: FontFamily, val mono: FontFamily)

val LocalPalette = staticCompositionLocalOf { lightPalette(accents[0].second) }
val LocalTypefaces = staticCompositionLocalOf {
  Typefaces(FontFamily.SansSerif, FontFamily.SansSerif, FontFamily.Monospace)
}

object Look {
  val colors: Palette
    @Composable get() = LocalPalette.current

  val heading: TextStyle
    @Composable
    get() =
        TextStyle(
            fontFamily = LocalTypefaces.current.heading,
            fontWeight = FontWeight.SemiBold,
            fontSize = 22.sp,
            lineHeight = 28.sp,
            color = colors.text,
        )

  val subheading: TextStyle
    @Composable get() = heading.copy(fontSize = 16.sp, lineHeight = 22.sp)

  val label: TextStyle
    @Composable
    get() =
        TextStyle(
            fontFamily = LocalTypefaces.current.text,
            fontWeight = FontWeight.SemiBold,
            fontSize = 14.sp,
            lineHeight = 19.sp,
            color = colors.text,
        )

  val body: TextStyle
    @Composable get() = label.copy(fontWeight = FontWeight.Normal)

  val note: TextStyle
    @Composable get() = body.copy(fontSize = 13.sp, lineHeight = 18.sp, color = colors.muted)

  val mono: TextStyle
    @Composable
    get() = body.copy(fontFamily = LocalTypefaces.current.mono, fontWeight = FontWeight.Medium)
}

@Composable
fun MemberTheme(
    choice: ThemeChoice,
    accent: Int,
    typefaces: Typefaces,
    content: @Composable () -> Unit,
) {
  val dark =
      when (choice) {
        ThemeChoice.Light -> false
        ThemeChoice.Dark -> true
        ThemeChoice.System -> isSystemInDarkTheme()
      }
  val (_, light, bright) = accents[accent.coerceIn(accents.indices)]
  CompositionLocalProvider(
      LocalPalette provides if (dark) darkPalette(bright) else lightPalette(light),
      LocalTypefaces provides typefaces,
      content = content,
  )
}
