package org.akhterm.mobile.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TerminalLineFormatterTest {
    @Test
    fun detectsBoxDrawingAndAsciiHorizontalRules() {
        assertTrue(TerminalLineFormatter.isHorizontalRuleLine("────────────────────────"))
        assertTrue(TerminalLineFormatter.isHorizontalRuleLine("  ════════════  "))
        assertTrue(TerminalLineFormatter.isHorizontalRuleLine("╭──────────────╮"))
        assertTrue(TerminalLineFormatter.isHorizontalRuleLine("--------"))
        assertFalse(TerminalLineFormatter.isHorizontalRuleLine("---"))
        assertFalse(TerminalLineFormatter.isHorizontalRuleLine("── status ──"))
        assertFalse(TerminalLineFormatter.isHorizontalRuleLine("esc to cancel"))
    }

    @Test
    fun collapsesRepeatedWrappedDividersAndOuterDividersInWrapMode() {
        val raw = listOf(
            "────────────────────────",
            ">",
            "────────────────────────",
            "",
            "────────────────────────",
            "  • Agent(self) · Reading file",
            "",
            "",
            "  • Agent(self) · Editing file",
            "────────────────────────",
            "esc to cancel",
            "────────────────────────",
        )
        val formatted = TerminalLineFormatter.formatLines(raw, wrapMode = true)
        assertEquals(
            listOf(
                TerminalDisplayItem.TextLine(">"),
                TerminalDisplayItem.Divider,
                TerminalDisplayItem.TextLine("  • Agent(self) · Reading file"),
                TerminalDisplayItem.TextLine(""),
                TerminalDisplayItem.TextLine("  • Agent(self) · Editing file"),
                TerminalDisplayItem.Divider,
                TerminalDisplayItem.TextLine("esc to cancel"),
            ),
            formatted,
        )
    }

    @Test
    fun preservesRawLinesVerbatimWhenWrapModeDisabled() {
        val raw = listOf("────────", "col1   col2", "────────")
        val formatted = TerminalLineFormatter.formatLines(raw, wrapMode = false)
        assertEquals(
            listOf(
                TerminalDisplayItem.TextLine("────────"),
                TerminalDisplayItem.TextLine("col1   col2"),
                TerminalDisplayItem.TextLine("────────"),
            ),
            formatted,
        )
    }
}
