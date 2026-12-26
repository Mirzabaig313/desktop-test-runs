package dev.framebind.composetwin

/** The tabs of the bottom bar, in the order the bar shows them (`Tab` in tab_form.rs). */
enum class Tab(val label: String, val icon: IconPaths) {
    HOME("Home", Lucide.HOUSE),
    PAGES("Pages", Lucide.LAYOUT_GRID),
    FIELDS("Fields", Lucide.TEXT_CURSOR_INPUT),
    LAB("Lab", Lucide.FLASK_CONICAL);

    /**
     * The title of the placeholder page a tab shows, or null for a tab with a page of its own.
     * The twin has no Fields or Lab page: those tabs show their title and nothing else.
     */
    val placeholderTitle: String? get() = if (this == FIELDS || this == LAB) label else null
}

/** How the page area changes from one [NavState] to the next. */
enum class Move(val slides: Boolean) {
    /** A page is pushed: it slides in from the end edge. */
    PUSH(true),

    /** A page is popped: it slides out to the end edge. */
    POP(true),

    /** Another tab: the new tab's root shows at once, as the gallery builds a new navigator. */
    TAB(false),
    NONE(false),
}

/**
 * Where the app is: the shown [screen] and the shown [tab]. Home is the root of every tab; a page
 * opened from a row is pushed on the shown tab, so each tab has its own back stack of at most one
 * page. The pages that only an `open` extra starts (the feed and the rest) are roots without a
 * bar and handle Back as before. The gallery's shell is `tab_form.rs`; TabShellTest holds the
 * rules. A value: each change returns a new state, or this one when nothing changes. Plain Kotlin,
 * so the JVM tests can read it.
 */
data class NavState(val screen: Screen = Screen.HOME, val tab: Tab = Tab.HOME) {
    /** Whether the tab bar belongs to this screen: the shell's tab roots and the pages pushed on them. */
    private val inShell: Boolean get() = screen == Screen.HOME || screen.parent == Screen.HOME

    /** The bar shows on the shell, and goes while the keyboard is up. */
    fun showsBar(imeUp: Boolean): Boolean = inShell && !imeUp

    /** Pushes [page] on the shown tab; a page the twin has not built, or one already pushed, changes nothing. */
    fun open(page: GalleryPage): NavState {
        val target = page.opens ?: return this
        return if (screen == Screen.HOME) copy(screen = target) else this
    }

    /**
     * A tap on [next]'s tab: another tab shows its root and drops the pushed page; the chosen tab
     * pops to its root, and at its root nothing happens.
     */
    fun selectTab(next: Tab): NavState {
        if (!inShell) return this
        return when {
            next != tab -> NavState(Screen.HOME, next)
            screen == Screen.HOME -> this
            else -> copy(screen = Screen.HOME)
        }
    }

    /**
     * Back: a pushed page pops; another tab's root shows Home; null leaves the app, which is
     * Home's root and the start-only pages.
     */
    fun back(): NavState? = when {
        screen.parent != null -> copy(screen = screen.parent)
        screen == Screen.HOME && tab != Tab.HOME -> NavState(Screen.HOME, Tab.HOME)
        else -> null
    }

    /** What changes going from this state to [next]. */
    fun moveTo(next: NavState): Move = when {
        next.tab != tab -> Move.TAB
        next.screen.parent == screen -> Move.PUSH
        screen.parent == next.screen -> Move.POP
        else -> Move.NONE
    }

    /**
     * The key of the saved state of what shows: a tab's root has its own, so Home keeps its count
     * and scroll while another tab shows; a pushed page has one that goes when it is popped.
     */
    val key: String get() = if (screen == Screen.HOME) "tab-${tab.name}" else screen.name
}
