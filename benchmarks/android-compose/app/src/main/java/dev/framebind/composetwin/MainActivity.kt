package dev.framebind.composetwin

import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.view.WindowManager
import android.view.contentcapture.ContentCaptureManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.VisibilityThreshold
import androidx.compose.animation.core.spring
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset

/**
 * The screens. Navigation is [NavState] and a `BackHandler`: no navigation library. A screen
 * with a [parent] is pushed over it and Back pops to it; one without is a root that Back leaves
 * the app from. HOME is the root of the tab shell (the tab says which page of it shows) and LIST
 * the page a row pushes on a tab. FEED, SHEETS, SHEETS_ISLAND, TRANSITION, LIVE_UPDATE,
 * CLIPBOARD, OVERLAY, CONTROLS, HTTPS, PLATFORM, IMAGES, GLASS and the Lists page's MIXED, REFRESH, GRID
 * and SECTIONS are only ever the first and only screen ([StartScreen], [SecurityStart]) and have
 * no tab bar; no button opens them. TRANSITION is the feed whose "Open" pushes TEXT.
 */
enum class Screen(val parent: Screen?) {
    HOME(null),
    LIST(HOME),
    FEED(null),
    SHEETS(null),
    SHEETS_ISLAND(null),
    TRANSITION(null),
    TEXT(TRANSITION),
    LIVE_UPDATE(null),
    CLIPBOARD(null),
    OVERLAY(null),
    CONTROLS(null),
    HTTPS(null),
    PLATFORM(null),
    IMAGES(null),
    MIXED(null),
    REFRESH(null),
    GRID(null),
    SECTIONS(null),
    GLASS(null),
}

/** What the Theme card shows and changes. */
@Immutable
class ThemeChoice(
    val mode: ThemeMode,
    val systemDark: Boolean,
    val choose: (ThemeMode) -> Unit,
) {
    val dark: Boolean get() = mode.isDark(systemDark)
}

/**
 * The one activity: edge to edge, the page area padded by the safe area (system bars, cutout
 * and keyboard), the footer below it, as the twin's MainActivity.
 */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // As the gallery's and the twin's release: out of screenshots and recents unless a local
        // test build opts in.
        if (!BuildConfig.ALLOW_SCREENSHOTS) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE,
            )
        }
        // As the gallery's host and the twin: no content capture of the page's text, and no view
        // in the app's autofill structure.
        getSystemService(ContentCaptureManager::class.java)?.setContentCaptureEnabled(false)
        window.decorView.importantForAutofill =
            View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        val start = SecurityStart.resolve(intent.getStringExtra(StartScreen.EXTRA_OPEN))
        setContent { App(this, start) }
    }
}

/** Bars over the page with no colour of their own; their icons follow the app's theme. */
private fun ComponentActivity.applyBars(dark: Boolean) {
    val style = if (dark) {
        SystemBarStyle.dark(Color.TRANSPARENT)
    } else {
        SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
    }
    enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
    window.isNavigationBarContrastEnforced = false
}

@Composable
private fun App(activity: ComponentActivity, start: Screen) {
    val systemDark = isSystemInDarkTheme()
    var mode by remember { mutableStateOf(ThemeMode.SYSTEM) }
    val theme = ThemeChoice(mode, systemDark) { mode = it }
    val dark = theme.dark
    DisposableEffect(dark) {
        activity.applyBars(dark)
        onDispose {}
    }
    var nav by remember { mutableStateOf(NavState(start)) }
    val update = { change: (NavState) -> NavState -> nav = change(nav) }
    // Back from Home's root is not handled here, so it leaves the app. The List page handles its
    // own Back first (it clears a selection before it pops).
    BackHandler(enabled = nav.screen != Screen.LIST && nav.back() != null) {
        nav.back()?.let { nav = it }
    }
    val imeUp = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    ComposeTwinTheme(dark) {
        Surface(color = AppTheme.colors.background, contentColor = AppTheme.colors.onSurface) {
            // The sheets page's sheet and dialog scrim reach the whole window, so they sit in
            // this box beside the padded column, not inside it.
            Box(Modifier.fillMaxSize()) {
                // The glass page reaches the window's bottom edge, as the gallery's.
                if (nav.screen == Screen.GLASS) {
                    GlassScreen()
                } else {
                    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
                        Pages(nav, theme, Modifier.weight(1f).fillMaxWidth(), update)
                        if (nav.showsBar(imeUp)) {
                            SoftTabBar(TAB_ITEMS, nav.tab.ordinal) { index ->
                                update { it.selectTab(Tab.entries[index]) }
                            }
                        }
                        FooterLine(activity.window)
                    }
                }
                when (nav.screen) {
                    Screen.SHEETS -> SheetsOverlay()
                    Screen.SHEETS_ISLAND -> SheetsOverlay(island = true)
                    else -> Unit
                }
            }
        }
    }
}

private val TAB_ITEMS = Tab.entries.map { it.label to it.icon }

/**
 * The page stack: a pushed page (List over a tab's root, the text page over the feed on the
 * transition page) slides in from the end edge on a spring with the gallery's SNAPPY values
 * (stiffness 700, damping ratio 1) while the page below shifts by a quarter of the width; Back
 * runs the reverse. A tab switch shows the other tab's root at once, with no slide, as the
 * gallery builds a new navigator for it. The pushed page is on the theme background and the page
 * below is dimmed ([PushLook]), as the gallery's navigator draws a push. A tab root's saveable
 * state (counter, scroll) is kept while it is covered or another tab shows, as the gallery keeps
 * its state in the app; its composition is dropped until it shows again. List's state goes when
 * it is popped ([PageStates]), so it opens at the top each time.
 */
@Composable
private fun Pages(
    nav: NavState,
    theme: ThemeChoice,
    modifier: Modifier,
    update: ((NavState) -> NavState) -> Unit,
) {
    val saved = rememberSaveableStateHolder()
    var shown by remember { mutableStateOf(nav) }
    // After the move: a page still leaving is not saved when it is disposed.
    LaunchedEffect(nav) {
        if (PageStates.droppedOnMove(shown.screen, nav.screen) != null) saved.removeState(shown.key)
        shown = nav
    }
    AnimatedContent(nav, modifier, transitionSpec = { moveOf() }, label = "pages") { s ->
        PageLook(s.screen) {
            saved.SaveableStateProvider(s.key) {
                val open = { page: GalleryPage -> update { it.open(page) } }
                when (s.screen) {
                    Screen.HOME -> TabRoot(s.tab, theme, open)
                    Screen.LIST -> ListScreen { update { it.back() ?: it } }
                    Screen.FEED, Screen.SHEETS, Screen.SHEETS_ISLAND -> FeedScreen()
                    Screen.TRANSITION -> FeedScreen { update { it.copy(screen = Screen.TEXT) } }
                    Screen.TEXT -> TextScreen()
                    Screen.LIVE_UPDATE -> LiveUpdateScreen()
                    Screen.CLIPBOARD -> ClipboardScreen()
                    Screen.OVERLAY -> OverlayScreen()
                    Screen.CONTROLS -> ControlsScreen()
                    Screen.HTTPS -> HttpsScreen()
                    Screen.PLATFORM -> PlatformScreen()
                    Screen.IMAGES -> ImagesScreen()
                    Screen.MIXED -> MixedListScreen()
                    Screen.REFRESH -> RefreshScreen()
                    Screen.GRID -> GridScreen()
                    Screen.SECTIONS -> SectionsScreen()
                    Screen.GLASS -> Unit // Drawn in the root box, without this page stack (App).
                }
            }
        }
    }
}

/** The page a tab opens on. */
@Composable
private fun TabRoot(tab: Tab, theme: ThemeChoice, open: (GalleryPage) -> Unit) {
    when (tab) {
        Tab.HOME -> HomeScreen(theme, open)
        Tab.PAGES -> PagesScreen(open)
        Tab.FIELDS, Tab.LAB -> PlaceholderScreen(tab.placeholderTitle.orEmpty())
    }
}

private val Snappy = spring(
    dampingRatio = PushLook.SPRING_DAMPING_RATIO,
    stiffness = PushLook.SPRING_STIFFNESS,
    visibilityThreshold = IntOffset.VisibilityThreshold,
)

private fun AnimatedContentTransitionScope<NavState>.moveOf(): ContentTransform {
    val move = initialState.moveTo(targetState)
    if (!move.slides) return EnterTransition.None togetherWith ExitTransition.None
    val push = move == Move.PUSH
    val transform = if (push) {
        slideInHorizontally(Snappy) { it } togetherWith
            slideOutHorizontally(Snappy) { -it / 4 }
    } else {
        slideInHorizontally(Snappy) { -it / 4 } togetherWith
            slideOutHorizontally(Snappy) { it }
    }
    // The pushed page (List, the text page) is drawn above its parent in both directions.
    transform.targetContentZIndex = if (push) 1f else 0f
    return transform
}
