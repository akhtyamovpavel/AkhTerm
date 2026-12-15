package org.akhterm.mobile.domain

import org.akhterm.mobile.data.model.PaneState
import org.akhterm.mobile.data.model.RemotePaneSummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class InboxGroupingTest {

    @Test
    fun returnsEmptyListWhenNoPanes() {
        assertTrue(InboxGrouping.groupPanes(emptyList()).isEmpty())
        assertTrue(InboxGrouping.sortByRecentActivity(emptyList()).isEmpty())
    }

    @Test
    fun groupsSectionsInStrictAttentionPriorityOrder() {
        val panes = listOf(
            pane(id = "5", state = PaneState.IDLE),
            pane(id = "4", state = PaneState.DONE),
            pane(id = "3", state = PaneState.WORKING),
            pane(id = "2", state = PaneState.ERROR),
            pane(id = "1", state = PaneState.WAITING),
        )

        val sections = InboxGrouping.groupPanes(panes)
        assertEquals(
            listOf(
                InboxSectionKind.NEEDS_APPROVAL,
                InboxSectionKind.ERROR,
                InboxSectionKind.WORKING,
                InboxSectionKind.DONE,
                InboxSectionKind.IDLE,
            ),
            sections.map { it.kind },
        )
        assertEquals("1", sections[0].panes.single().paneId)
        assertEquals("2", sections[1].panes.single().paneId)
        assertEquals("3", sections[2].panes.single().paneId)
        assertEquals("4", sections[3].panes.single().paneId)
        assertEquals("5", sections[4].panes.single().paneId)
    }

    @Test
    fun omitsEmptySectionsAndKeepsStandardFourBucketOrder() {
        val panes = listOf(
            pane(id = "10", state = PaneState.IDLE),
            pane(id = "8", state = PaneState.DONE),
            pane(id = "6", state = PaneState.WORKING),
            pane(id = "4", state = PaneState.WAITING),
        )

        val sections = InboxGrouping.groupPanes(panes)
        assertEquals(
            listOf(
                InboxSectionKind.NEEDS_APPROVAL,
                InboxSectionKind.WORKING,
                InboxSectionKind.DONE,
                InboxSectionKind.IDLE,
            ),
            sections.map { it.kind },
        )
    }

    @Test
    fun sortsWithinSectionByUnreadActiveFocusedTabAndNumericPaneIdWhenActivityEqual() {
        val panes = listOf(
            pane(id = "10", tabId = 2, state = PaneState.WAITING, unread = false, activeTab = false, focusedPane = false),
            pane(id = "2", tabId = 2, state = PaneState.WAITING, unread = false, activeTab = false, focusedPane = false),
            pane(id = "7", tabId = 3, state = PaneState.WAITING, unread = true, activeTab = false, focusedPane = false),
            pane(id = "3", tabId = 1, state = PaneState.WAITING, unread = true, activeTab = true, focusedPane = false),
            pane(id = "4", tabId = 1, state = PaneState.WAITING, unread = true, activeTab = true, focusedPane = true),
        )

        val section = InboxGrouping.groupPanes(panes).single()
        assertEquals(InboxSectionKind.NEEDS_APPROVAL, section.kind)
        assertEquals(
            listOf("4", "3", "7", "2", "10"),
            section.panes.map { it.paneId },
        )
    }

    @Test
    fun sortsByLastActivityDescendingAcrossAllStates() {
        val panes = listOf(
            pane(id = "1", state = PaneState.WAITING, lastActivityUnix = 1_700_000_100L),
            pane(id = "2", state = PaneState.IDLE, lastActivityUnix = 1_700_000_500L),
            pane(id = "3", state = PaneState.WORKING, lastActivityUnix = 1_700_000_300L),
            pane(id = "4", state = PaneState.DONE, lastActivityUnix = null),
        )

        val sorted = InboxGrouping.sortByRecentActivity(panes)
        assertEquals(listOf("2", "3", "1", "4"), sorted.map { it.paneId })
    }

    @Test
    fun filtersByTabTitleAgentRepoBranchSshHostAndMultiTokenCyrillic() {
        val panes = listOf(
            pane(
                id = "11",
                tabTitle = "Бэкенд оплат",
                agent = "Claude Code",
                repoName = "billing-api",
                branchBadge = "fix/webhook",
                state = PaneState.WORKING,
            ),
            pane(
                id = "12",
                tabTitle = "prod shell",
                agent = "AGY",
                repoName = "infra",
                branchBadge = "main",
                sshHost = "gpu-cluster-2",
                state = PaneState.IDLE,
                previewLines = listOf("nvidia-smi ok"),
            ),
        )

        assertEquals(listOf("11", "12"), InboxGrouping.filterPanes(panes, "   ").map { it.paneId })
        assertEquals(listOf("11"), InboxGrouping.filterPanes(panes, "бэкенд claude").map { it.paneId })
        assertEquals(listOf("11"), InboxGrouping.filterPanes(panes, "webhook").map { it.paneId })
        assertEquals(listOf("12"), InboxGrouping.filterPanes(panes, "gpu-cluster").map { it.paneId })
        assertEquals(listOf("12"), InboxGrouping.filterPanes(panes, "nvidia").map { it.paneId })
        assertTrue(InboxGrouping.filterPanes(panes, "бэкенд gpu-cluster").isEmpty())
    }

    private fun pane(
        id: String,
        tabId: Long = 1L,
        tabTitle: String = "tab-$tabId",
        agent: String = "Claude Code",
        repoName: String = "akhterm-rs",
        branchBadge: String = "main",
        sshHost: String? = null,
        state: PaneState,
        unread: Boolean = false,
        activeTab: Boolean = false,
        focusedPane: Boolean = false,
        lastActivityUnix: Long? = null,
        previewLines: List<String> = emptyList(),
    ): RemotePaneSummary = RemotePaneSummary(
        paneId = id,
        tabId = tabId,
        tabTitle = tabTitle,
        activeTab = activeTab,
        focusedPane = focusedPane,
        agent = agent,
        repoName = repoName,
        branchBadge = branchBadge,
        isWorktree = false,
        sshHost = sshHost,
        state = state,
        lastActivityUnix = lastActivityUnix,
        unread = unread,
        previewLines = previewLines,
    )
}
