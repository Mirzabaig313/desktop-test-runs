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

@Immutable
class ThemeChoice(
    val mode: ThemeMode,
    val systemDark: Boolean,
    val choose: (ThemeMode) -> Unit,
) {
    val dark: Boolean get() = mode.isDark(systemDark)
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!BuildConfig.ALLOW_SCREENSHOTS) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE,
            )
        }
        getSystemService(ContentCaptureManager::class.java)?.setContentCaptureEnabled(false)
        window.decorView.importantForAutofill =
            View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        val start = SecurityStart.resolve(intent.getStringExtra(StartScreen.EXTRA_OPEN))
        setContent { App(this, start) }
    }
}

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
    BackHandler(enabled = nav.screen != Screen.LIST && nav.back() != null) {
        nav.back()?.let { nav = it }
    }
    val imeUp = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    ComposeTwinTheme(dark) {
        Surface(color = AppTheme.colors.background, contentColor = AppTheme.colors.onSurface) {
            Box(Modifier.fillMaxSize()) {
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

@Composable
private fun Pages(
    nav: NavState,
    theme: ThemeChoice,
    modifier: Modifier,
    update: ((NavState) -> NavState) -> Unit,
) {
    val saved = rememberSaveableStateHolder()
    var shown by remember { mutableStateOf(nav) }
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
                    Screen.GLASS -> Unit
                }
            }
        }
    }
}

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
    transform.targetContentZIndex = if (push) 1f else 0f
    return transform
}
