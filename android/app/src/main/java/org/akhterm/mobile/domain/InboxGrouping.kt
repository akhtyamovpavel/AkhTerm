package org.akhterm.mobile.domain

import org.akhterm.mobile.data.model.PaneState
import org.akhterm.mobile.data.model.RemotePaneSummary

enum class InboxSortMode {
    RECENT,
    BY_STATE,
}

enum class InboxSectionKind(val priority: Int) {
    NEEDS_APPROVAL(0),
    ERROR(1),
    WORKING(2),
    DONE(3),
    IDLE(4),
}

data class InboxSection(
    val kind: InboxSectionKind,
    val panes: List<RemotePaneSummary>,
)

object InboxGrouping {
    fun sectionFor(state: PaneState): InboxSectionKind = when (state) {
        PaneState.WAITING -> InboxSectionKind.NEEDS_APPROVAL
        PaneState.ERROR -> InboxSectionKind.ERROR
        PaneState.WORKING -> InboxSectionKind.WORKING
        PaneState.DONE -> InboxSectionKind.DONE
        PaneState.IDLE -> InboxSectionKind.IDLE
    }

    /**
     * Filters panes by a whitespace-separated search query (case-insensitive AND across tokens).
     * Matches tab title, agent, repo, branch, SSH host, pane ID, and preview lines.
     */
    fun filterPanes(panes: List<RemotePaneSummary>, query: String): List<RemotePaneSummary> {
        val tokens = query.trim().lowercase().split(WHITESPACE_REGEX).filter { it.isNotEmpty() }
        if (tokens.isEmpty()) return panes
        return panes.filter { pane -> matchesAllTokens(pane, tokens) }
    }

    private fun matchesAllTokens(pane: RemotePaneSummary, tokens: List<String>): Boolean {
        val fields = buildList {
            add(pane.tabTitle)
            add(pane.agent)
            add(pane.repoName)
            add(pane.branchBadge)
            pane.sshHost?.let { add(it) }
            add(pane.paneId)
            addAll(pane.previewLines)
        }
        return tokens.all { token ->
            fields.any { field -> field.contains(token, ignoreCase = true) }
        }
    }

    /**
     * Sorts panes strictly by most recent activity descending (`lastActivityUnix DESC`),
     * breaking ties by unread, active tab, focused pane, tab order, and numeric pane id.
     */
    fun sortByRecentActivity(panes: List<RemotePaneSummary>): List<RemotePaneSummary> {
        if (panes.size <= 1) return panes
        return panes.sortedWith(PANE_COMPARATOR)
    }

    /**
     * Groups panes by attention priority:
     * Needs Approval -> Error -> Working -> Done -> Idle.
     * Empty sections are omitted. Within each section, most recently active panes come first,
     * followed by unread, active tab, focused pane, tab order, and numeric pane id.
     */
    fun groupPanes(panes: List<RemotePaneSummary>): List<InboxSection> {
        if (panes.isEmpty()) return emptyList()

        val grouped = panes.groupBy { sectionFor(it.state) }
        return InboxSectionKind.entries
            .sortedBy { it.priority }
            .mapNotNull { kind ->
                val items = grouped[kind]?.sortedWith(PANE_COMPARATOR)
                if (items.isNullOrEmpty()) null else InboxSection(kind = kind, panes = items)
            }
    }

    private val WHITESPACE_REGEX = Regex("\\s+")

    private val PANE_COMPARATOR = Comparator<RemotePaneSummary> { a, b ->
        compareValuesBy(
            a,
            b,
            { -(it.lastActivityUnix ?: 0L) },
            { !it.unread },
            { !it.activeTab },
            { !it.focusedPane },
            { it.tabId },
            { it.paneId.toLongOrNull() ?: Long.MAX_VALUE },
            { it.paneId },
        )
    }
}
