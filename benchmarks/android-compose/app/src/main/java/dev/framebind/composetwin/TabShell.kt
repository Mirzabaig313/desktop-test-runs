package dev.framebind.composetwin

enum class Tab(val label: String, val icon: IconPaths) {
    HOME("Home", Lucide.HOUSE),
    PAGES("Pages", Lucide.LAYOUT_GRID),
    FIELDS("Fields", Lucide.TEXT_CURSOR_INPUT),
    LAB("Lab", Lucide.FLASK_CONICAL);

    /** Null for a tab with a page of its own. The Fields and Lab tabs are not built here. */
    val placeholderTitle: String? get() = if (this == FIELDS || this == LAB) label else null
}

enum class Move(val slides: Boolean) {
    PUSH(true),

    POP(true),

    TAB(false),
    NONE(false),
}

data class NavState(val screen: Screen = Screen.HOME, val tab: Tab = Tab.HOME) {
    private val inShell: Boolean get() = screen == Screen.HOME || screen.parent == Screen.HOME

    fun showsBar(imeUp: Boolean): Boolean = inShell && !imeUp

    fun open(page: GalleryPage): NavState {
        val target = page.opens ?: return this
        return if (screen == Screen.HOME) copy(screen = target) else this
    }

    fun selectTab(next: Tab): NavState {
        if (!inShell) return this
        return when {
            next != tab -> NavState(Screen.HOME, next)
            screen == Screen.HOME -> this
            else -> copy(screen = Screen.HOME)
        }
    }

    fun back(): NavState? = when {
        screen.parent != null -> copy(screen = screen.parent)
        screen == Screen.HOME && tab != Tab.HOME -> NavState(Screen.HOME, Tab.HOME)
        else -> null
    }

    fun moveTo(next: NavState): Move = when {
        next.tab != tab -> Move.TAB
        next.screen.parent == screen -> Move.PUSH
        screen.parent == next.screen -> Move.POP
        else -> Move.NONE
    }

    val key: String get() = if (screen == Screen.HOME) "tab-${tab.name}" else screen.name
}
