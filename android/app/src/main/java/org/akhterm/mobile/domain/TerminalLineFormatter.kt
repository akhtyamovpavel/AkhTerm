package org.akhterm.mobile.domain

sealed interface TerminalDisplayItem {
    data class TextLine(val text: String) : TerminalDisplayItem
    data object Divider : TerminalDisplayItem
}

object TerminalLineFormatter {
    private val RULE_CHARS: Set<Char> = setOf(
        '─', '━', '═', '╌', '╍', '┄', '┅', '┈', '┉',
        '-', '_', '=', '~',
        '╭', '╮', '╰', '╯', '┌', '┐', '└', '┘',
        '├', '┤', '┬', '┴', '┼',
    )

    fun isHorizontalRuleLine(line: String): Boolean {
        val trimmed = line.trim()
        if (trimmed.length < 4) return false
        var ruleCount = 0
        for (ch in trimmed) {
            if (ch.isWhitespace()) continue
            if (ch !in RULE_CHARS) return false
            ruleCount++
        }
        return ruleCount >= 4
    }

    fun formatLines(rawLines: List<String>, wrapMode: Boolean): List<TerminalDisplayItem> {
        if (rawLines.isEmpty()) return emptyList()
        if (!wrapMode) {
            return rawLines.map { TerminalDisplayItem.TextLine(it) }
        }

        val out = ArrayList<TerminalDisplayItem>(rawLines.size)
        var pendingBlank = false

        for (raw in rawLines) {
            when {
                raw.isBlank() -> {
                    if (out.isNotEmpty()) {
                        pendingBlank = true
                    }
                }

                isHorizontalRuleLine(raw) -> {
                    pendingBlank = false
                    if (out.lastOrNull() != TerminalDisplayItem.Divider) {
                        out.add(TerminalDisplayItem.Divider)
                    }
                }

                else -> {
                    if (pendingBlank && out.isNotEmpty() && out.last() != TerminalDisplayItem.Divider) {
                        out.add(TerminalDisplayItem.TextLine(""))
                    }
                    pendingBlank = false
                    out.add(TerminalDisplayItem.TextLine(raw))
                }
            }
        }

        while (out.firstOrNull() == TerminalDisplayItem.Divider) {
            out.removeAt(0)
        }
        while (out.lastOrNull() == TerminalDisplayItem.Divider) {
            out.removeAt(out.lastIndex)
        }
        return out
    }
}
