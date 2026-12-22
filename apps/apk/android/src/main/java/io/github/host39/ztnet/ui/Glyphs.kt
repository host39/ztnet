// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
package io.github.host39.ztnet.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** The line icons of the design (#17), drawn on a 24 by 24 grid. */
object Glyphs {
  val Home = line("Home", "M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z")
  val Shield = line("Shield", "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z")
  val Pulse = line("Pulse", "M3 12h4l3 8 4-16 3 8h4")
  val Search = line("Search", "M4 11a7 7 0 1 0 14 0a7 7 0 1 0-14 0M20 20l-4-4")
  val Globe =
      line(
          "Globe",
          "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M3 12h18M12 3c3 3 4 6 4 9s-1 6-4 9c-3-3-4-6-4-9s1-6 4-9",
      )
  val Wifi =
      line("Wifi", "M2 9a15 15 0 0 1 20 0M5.5 12.8a10 10 0 0 1 13 0M9 16.4a5 5 0 0 1 6 0M12 20h.01")
  val Bars = line("Bars", "M5 20v-3M10 20v-7M15 20V9M20 20V4", 3f)
  val Lan = line("Lan", "M9 3h6v5H9zM3 16h6v5H3zM15 16h6v5h-6zM12 8v4M6 16v-4h12v4")
  val Lines = line("Lines", "M4 6h16M4 12h10M4 18h16")
  val Copy = line("Copy", "M9 9h11v11H9zM5 15H4V4h11v1")
  val Check = line("Check", "M5 12.5l4.5 4.5L19 7.5")
  val Close = line("Close", "M6 6l12 12M18 6L6 18")
  val Plus = line("Plus", "M12 5v14M5 12h14")
  val Forward = line("Forward", "M9 5l7 7-7 7")
  val Back = line("Back", "M15 5l-7 7 7 7")
  val Dots = line("Dots", "M5 12h.01M12 12h.01M19 12h.01", 3f)
  val Pause = line("Pause", "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M10 9v6M14 9v6")
  val Clock = line("Clock", "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M12 7v5l3 2")
  val Lock = line("Lock", "M5 11h14v10H5zM8 11V7a4 4 0 0 1 8 0v4")
  val Help =
      line(
          "Help",
          "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M9.5 9.2a2.6 2.6 0 0 1 5 .8c0 1.8-2.5 2.2-2.5 4M12 17h.01",
      )
  val Settings =
      line(
          "Settings",
          "M4 7h9M17 7h3M4 17h3M11 17h9M13 7a2 2 0 1 0 4 0a2 2 0 1 0-4 0M7 17a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
      )
  val Alert = line("Alert", "M12 4l9 16H3zM12 10v4M12 17h.01")

  private fun line(name: String, path: String, width: Float = 1.8f): ImageVector =
      ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
          .addPath(
              addPathNodes(path),
              stroke = SolidColor(Color.Black),
              strokeLineWidth = width,
              strokeLineCap = StrokeCap.Round,
              strokeLineJoin = StrokeJoin.Round,
          )
          .build()

  /** The brand kit's mark, Node Z on its tile. */
  val Mark: ImageVector = run {
    val tile = SolidColor(Color(0xFFB4532A))
    val cream = SolidColor(Color(0xFFFFF4E6))
    fun nodes(r: Int) =
        listOf(34 to 38, 94 to 38, 34 to 90, 94 to 90).joinToString("") { (x, y) ->
          "M${x - r} ${y}a$r $r 0 1 0 ${2 * r} 0a$r $r 0 1 0 ${-2 * r} 0z"
        }
    ImageVector.Builder("Mark", 32.dp, 32.dp, 128f, 128f)
        .addPath(
            addPathNodes(
                "M28 0H100A28 28 0 0 1 128 28V100A28 28 0 0 1 100 128H28A28 28 0 0 1 0 100V28A28 28 0 0 1 28 0z"
            ),
            fill = tile,
        )
        .addPath(
            addPathNodes("M34 38H94L34 90H94"),
            stroke = cream,
            strokeLineWidth = 10f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        )
        .addPath(addPathNodes(nodes(13)), fill = cream)
        .addPath(addPathNodes(nodes(5)), fill = tile)
        .build()
  }
}
