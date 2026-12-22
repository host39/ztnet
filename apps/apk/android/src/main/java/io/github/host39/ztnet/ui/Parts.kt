// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val cardShape = RoundedCornerShape(12.dp)
private val buttonShape = RoundedCornerShape(8.dp)

@Composable
fun Words(
    text: String,
    style: TextStyle = Look.body,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    align: TextAlign? = null,
    maxLines: Int = Int.MAX_VALUE,
) {
  BasicText(
      text,
      modifier,
      style.merge(TextStyle(color = color, textAlign = align ?: TextAlign.Start)),
      maxLines = maxLines,
      overflow = TextOverflow.Ellipsis,
  )
}

@Composable
fun Glyph(
    glyph: ImageVector,
    color: Color = Look.colors.text,
    modifier: Modifier = Modifier.size(20.dp),
) {
  Image(glyph, null, modifier, colorFilter = ColorFilter.tint(color))
}

@Composable
fun Mark(modifier: Modifier) {
  Image(Glyphs.Mark, null, modifier)
}

@Composable
fun Title(text: String, modifier: Modifier = Modifier, style: TextStyle = Look.heading) {
  Words(text, style, modifier.semantics { heading() })
}

@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
  Column(
      modifier
          .fillMaxWidth()
          .clip(cardShape)
          .background(Look.colors.card)
          .border(1.dp, Look.colors.border, cardShape),
      content = content,
  )
}

@Composable
fun Line() {
  Spacer(Modifier.fillMaxWidth().height(1.dp).background(Look.colors.border.copy(alpha = 0.7f)))
}

/** A card of rows with a line between them. */
@Composable
fun Rows(vararg rows: (@Composable () -> Unit)?, modifier: Modifier = Modifier) {
  Card(modifier) {
    rows.filterNotNull().forEachIndexed { index, row ->
      if (index > 0) Line()
      row()
    }
  }
}

@Composable
fun Item(
    title: String,
    note: String = "",
    glyph: ImageVector? = null,
    onClick: (() -> Unit)? = null,
    enabled: Boolean = true,
    end: @Composable RowScope.() -> Unit = {},
) {
  Row(
      Modifier.fillMaxWidth()
          .then(
              if (onClick != null) {
                Modifier.clickable(enabled, role = Role.Button, onClick = onClick)
              } else Modifier
          )
          .alpha(if (enabled) 1f else 0.5f)
          .heightIn(min = 56.dp)
          .padding(horizontal = 14.dp, vertical = 9.dp),
      horizontalArrangement = Arrangement.spacedBy(12.dp),
      verticalAlignment = Alignment.CenterVertically,
  ) {
    if (glyph != null) Glyph(glyph)
    Column(Modifier.weight(1f)) {
      Words(title, Look.label)
      if (note.isNotEmpty()) Words(note, Look.note)
    }
    end()
  }
}

@Composable
fun Value(text: String) {
  Words(text, Look.note, Modifier, maxLines = 1)
  Glyph(Glyphs.Forward, Look.colors.muted, Modifier.size(16.dp))
}

/** A row that is one switch. */
@Composable
fun SwitchRow(
    title: String,
    note: String,
    on: Boolean,
    glyph: ImageVector? = null,
    enabled: Boolean = true,
    onChange: (Boolean) -> Unit,
) {
  Row(
      Modifier.fillMaxWidth()
          .toggleable(on, enabled, Role.Switch, onValueChange = onChange)
          .alpha(if (enabled) 1f else 0.5f)
          .heightIn(min = 56.dp)
          .padding(horizontal = 14.dp, vertical = 9.dp),
      horizontalArrangement = Arrangement.spacedBy(12.dp),
      verticalAlignment = Alignment.CenterVertically,
  ) {
    if (glyph != null) Glyph(glyph)
    Column(Modifier.weight(1f)) {
      Words(title, Look.label)
      if (note.isNotEmpty()) Words(note, Look.note)
    }
    Knob(on)
  }
}

/** The drawing of a switch; the row or box around it takes the tap. */
@Composable
fun Knob(on: Boolean, large: Boolean = false) {
  val height = if (large) 32.dp else 26.dp
  val width = if (large) 58.dp else 46.dp
  val track by animateColorAsState(if (on) Look.colors.accent else Look.colors.off)
  val shift by animateDpAsState(if (on) width - height else 0.dp)
  Box(Modifier.size(width, height).clip(CircleShape).background(track)) {
    Box(
        Modifier.offset(x = shift)
            .padding(3.dp)
            .size(height - 6.dp)
            .clip(CircleShape)
            .background(if (on) Look.colors.onAccent else Color.White)
    )
  }
}

enum class Tone {
  Good,
  Warning,
  Danger,
  Accent,
  Quiet,
}

@Composable
fun Pill(text: String, tone: Tone, glyph: ImageVector? = null) {
  val colors = Look.colors
  val (ink, tint) =
      when (tone) {
        Tone.Good -> colors.good to colors.goodTint
        Tone.Warning -> colors.warning to colors.warningTint
        Tone.Danger -> colors.danger to colors.dangerTint
        Tone.Accent -> colors.accentText to colors.accentTint
        Tone.Quiet -> colors.quiet to colors.quietTint
      }
  Row(
      Modifier.clip(CircleShape).background(tint).padding(horizontal = 9.dp, vertical = 3.dp),
      horizontalArrangement = Arrangement.spacedBy(4.dp),
      verticalAlignment = Alignment.CenterVertically,
  ) {
    if (glyph != null) Glyph(glyph, ink, Modifier.size(13.dp))
    Words(text, Look.label.copy(fontSize = 12.5.sp, fontWeight = FontWeight.Medium), color = ink)
  }
}

enum class Kind {
  Primary,
  Plain,
  Danger,
}

@Composable
fun Press(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: Kind = Kind.Plain,
    glyph: ImageVector? = null,
    enabled: Boolean = true,
    large: Boolean = false,
) {
  val colors = Look.colors
  val ink =
      when (kind) {
        Kind.Primary -> colors.onAccent
        Kind.Plain -> colors.text
        Kind.Danger -> colors.danger
      }
  Row(
      modifier
          .alpha(if (enabled) 1f else 0.5f)
          .heightIn(min = if (large) 46.dp else 36.dp)
          .clip(buttonShape)
          .background(if (kind == Kind.Primary) colors.accent else colors.card)
          .then(
              if (kind == Kind.Primary) Modifier
              else {
                val edge =
                    if (kind == Kind.Danger) colors.danger.copy(alpha = 0.4f) else colors.border
                Modifier.border(BorderStroke(1.dp, edge), buttonShape)
              }
          )
          .clickable(enabled, role = Role.Button, onClick = onClick)
          .padding(horizontal = 13.dp, vertical = 7.dp),
      horizontalArrangement = Arrangement.spacedBy(7.dp, Alignment.CenterHorizontally),
      verticalAlignment = Alignment.CenterVertically,
  ) {
    if (glyph != null) Glyph(glyph, ink, Modifier.size(16.dp))
    Words(
        text,
        Look.label.copy(fontWeight = FontWeight.Medium),
        color = ink,
        maxLines = 2,
        align = TextAlign.Center,
    )
  }
}

@Composable
fun TextLink(text: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
  Words(
      text,
      Look.body.copy(textDecoration = TextDecoration.Underline),
      modifier.clickable(role = Role.Button, onClick = onClick).padding(4.dp),
      color = Look.colors.accentText,
      align = TextAlign.Center,
  )
}

@Composable
fun GlyphButton(
    glyph: ImageVector,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    framed: Boolean = false,
) {
  val colors = Look.colors
  Box(
      modifier
          .size(44.dp)
          .clip(buttonShape)
          .then(
              if (framed) Modifier.background(colors.card).border(1.dp, colors.border, buttonShape)
              else Modifier
          )
          .clickable(role = Role.Button, onClick = onClick)
          .semantics { contentDescription = label },
      contentAlignment = Alignment.Center,
  ) {
    Glyph(glyph, colors.text, Modifier.size(19.dp))
  }
}

/** Chips that filter a list; one is always chosen. */
@Composable
fun Chips(options: List<String>, chosen: Int, onChoose: (Int) -> Unit) {
  val colors = Look.colors
  Row(
      Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
      horizontalArrangement = Arrangement.spacedBy(8.dp),
  ) {
    options.forEachIndexed { index, option ->
      val on = index == chosen
      Box(
          Modifier.heightIn(min = 36.dp)
              .clip(CircleShape)
              .background(if (on) colors.accentTint else colors.card)
              .border(
                  1.dp,
                  if (on) colors.accent.copy(alpha = 0.5f) else colors.border,
                  CircleShape,
              )
              .selectable(on, role = Role.Tab) { onChoose(index) }
              .padding(horizontal = 13.dp, vertical = 8.dp),
          contentAlignment = Alignment.Center,
      ) {
        Words(
            option,
            Look.label.copy(fontWeight = FontWeight.Medium),
            color = if (on) colors.accentText else colors.text,
        )
      }
    }
  }
}

/** A few choices side by side, of which one or none is chosen. */
@Composable
fun Segments(
    options: List<String>,
    chosen: Int?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onChoose: (Int) -> Unit,
) {
  val colors = Look.colors
  Row(
      modifier
          .fillMaxWidth()
          .alpha(if (enabled) 1f else 0.5f)
          .height(IntrinsicSize.Min)
          .clip(buttonShape)
          .background(colors.card)
          .border(1.dp, colors.border, buttonShape)
  ) {
    options.forEachIndexed { index, option ->
      if (index > 0) Spacer(Modifier.width(1.dp).fillMaxHeight().background(colors.border))
      val on = index == chosen
      Box(
          Modifier.weight(1f)
              .fillMaxHeight()
              .heightIn(min = 42.dp)
              .background(if (on) colors.accentTint else colors.card)
              .selectable(on, enabled, Role.RadioButton) { onChoose(index) }
              .padding(horizontal = 6.dp, vertical = 9.dp),
          contentAlignment = Alignment.Center,
      ) {
        Words(
            option,
            Look.label.copy(fontWeight = FontWeight.Medium),
            color = if (on) colors.accentText else colors.text,
            align = TextAlign.Center,
        )
      }
    }
  }
}

@Composable
fun Field(
    label: String,
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    mono: Boolean = false,
    secret: Boolean = false,
    type: KeyboardType = KeyboardType.Text,
    action: ImeAction = ImeAction.Next,
    onDone: () -> Unit = {},
) {
  Column(modifier, verticalArrangement = Arrangement.spacedBy(5.dp)) {
    if (label.isNotEmpty())
        Words(label, Look.label.copy(fontSize = 13.sp, fontWeight = FontWeight.Medium))
    Input(value, onChange, Modifier.fillMaxWidth(), label, mono, secret, type, action, onDone)
  }
}

@Composable
fun Input(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier,
    label: String,
    mono: Boolean = false,
    secret: Boolean = false,
    type: KeyboardType = KeyboardType.Text,
    action: ImeAction = ImeAction.Done,
    onDone: () -> Unit = {},
) {
  val colors = Look.colors
  BasicTextField(
      value,
      onChange,
      modifier.semantics { contentDescription = label },
      textStyle = if (mono) Look.mono else Look.body,
      singleLine = true,
      cursorBrush = SolidColor(colors.accent),
      visualTransformation =
          if (secret) PasswordVisualTransformation() else VisualTransformation.None,
      keyboardOptions =
          KeyboardOptions(
              keyboardType = if (secret) KeyboardType.Password else type,
              imeAction = action,
          ),
      keyboardActions = KeyboardActions(onDone = { onDone() }, onSearch = { onDone() }),
      decorationBox = { field ->
        Box(
            Modifier.heightIn(min = 46.dp)
                .clip(buttonShape)
                .background(colors.card)
                .border(1.dp, colors.off, buttonShape)
                .padding(horizontal = 12.dp, vertical = 12.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
          field()
        }
      },
  )
}

/** An app's icon, or its first letter while the icon loads or when it has none. */
@Composable
fun AppTile(name: String, icon: ImageBitmap?, large: Boolean = false) {
  val size = if (large) 44.dp else 36.dp
  if (icon != null) {
    Image(icon, null, Modifier.size(size).clip(buttonShape))
  } else {
    Tile(size, Look.colors.quietTint) {
      Words(name.take(1).uppercase(), Look.label, color = Look.colors.quiet)
    }
  }
}

@Composable
fun Tile(
    size: Dp,
    color: Color,
    content: @Composable () -> Unit,
) {
  Box(
      Modifier.size(size).clip(buttonShape).background(color),
      contentAlignment = Alignment.Center,
  ) {
    content()
  }
}

@Composable
fun Note(text: String, glyph: ImageVector? = null, color: Color = Look.colors.muted) {
  Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
    if (glyph != null) Glyph(glyph, color, Modifier.size(16.dp).offset(y = 1.dp))
    Words(text, Look.note, color = color)
  }
}

/** A framed message with an optional button. */
@Composable
fun Notice(
    text: String,
    tone: Tone,
    action: String = "",
    onAction: () -> Unit = {},
) {
  val colors = Look.colors
  val (ink, tint) =
      when (tone) {
        Tone.Danger -> colors.danger to colors.dangerTint
        Tone.Warning -> colors.warning to colors.warningTint
        else -> colors.accentText to colors.accentTint
      }
  Row(
      Modifier.fillMaxWidth().clip(cardShape).background(tint).padding(12.dp),
      horizontalArrangement = Arrangement.spacedBy(10.dp),
      verticalAlignment = Alignment.CenterVertically,
  ) {
    Glyph(Glyphs.Alert, ink, Modifier.size(18.dp))
    Words(text, Look.note, Modifier.weight(1f), color = ink)
    if (action.isNotEmpty()) Press(action, onAction)
  }
}

/** A page's scrolling column with the design's margins. */
@Composable
fun Page(content: @Composable ColumnScope.() -> Unit) {
  Column(
      Modifier.fillMaxSize()
          .imePadding()
          .verticalScroll(rememberScrollState())
          .padding(PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 20.dp)),
      verticalArrangement = Arrangement.spacedBy(14.dp),
      content = content,
  )
}

/** The bar of a page opened from another one. */
@Composable
fun BackBar(title: String, onBack: () -> Unit) {
  Row(
      Modifier.fillMaxWidth().padding(start = 8.dp, end = 16.dp, top = 8.dp, bottom = 8.dp),
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(6.dp),
  ) {
    GlyphButton(Glyphs.Back, "Back", onBack)
    Title(title)
  }
}

/** A sheet from the bottom over a dimmed page. */
@Composable
fun Sheet(title: String, onClose: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
  Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
    Box(
        Modifier.fillMaxSize()
            .background(Color(0xFF1B2329).copy(alpha = 0.45f))
            .clickable(onClickLabel = "Close", onClick = onClose)
    )
    Column(
        Modifier.statusBarsPadding()
            .padding(top = 40.dp)
            .fillMaxWidth()
            .clip(RoundedCornerShape(topStart = 18.dp, topEnd = 18.dp))
            .background(Look.colors.card)
            // Taps between the controls stay on the sheet.
            .pointerInput(Unit) { detectTapGestures {} }
            .imePadding()
            .navigationBarsPadding()
            .verticalScroll(rememberScrollState())
            .padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      Box(
          Modifier.align(Alignment.CenterHorizontally)
              .size(42.dp, 4.dp)
              .clip(CircleShape)
              .background(Look.colors.off)
      )
      if (title.isNotEmpty()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
          Title(title, Modifier.weight(1f), Look.heading.copy(fontSize = 19.sp))
          GlyphButton(Glyphs.Close, "Close", onClose, framed = true)
        }
      }
      content()
    }
  }
}
