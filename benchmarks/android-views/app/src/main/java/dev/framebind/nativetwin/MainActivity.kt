package dev.framebind.nativetwin

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.contentcapture.ContentCaptureManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import dev.framebind.nativetwin.pages.HomePage

/**
 * The theme the app shows: the system's, or one chosen on the Home page (the gallery's
 * `ThemeMode`).
 */
enum class ThemeMode {
    SYSTEM, LIGHT, DARK;

    fun isDark(systemDark: Boolean): Boolean = when (this) {
        SYSTEM -> systemDark
        LIGHT -> false
        DARK -> true
    }
}

/**
 * The twin's one activity, as the gallery's: a stack of page views (not one activity per
 * page), the footer below it, edge to edge with the root padded by the system-bar insets.
 *
 * Push slides the new page in from the end edge on a [Spring.snappy] spring while the page below
 * shifts by −25% of the width and is dimmed by 30% black; pop runs the reverse and drops the
 * page. The motion moves `translationX` and `alpha` only (render properties: no layout). At rest
 * the covered page is invisible (the gallery parks covered screens unpainted) and no frame is
 * requested.
 */
class MainActivity : Activity() {
    var themeMode = ThemeMode.SYSTEM
        private set
    var systemDark = false
        private set
    val dark: Boolean get() = themeMode.isDark(systemDark)

    private lateinit var root: LinearLayout
    private lateinit var stack: StackLayout
    private lateinit var dim: View
    private lateinit var footer: Footer
    private lateinit var shellUi: Ui
    private val pages = ArrayList<Page>()

    /** The top page's x, in dp: from the width (off screen) to 0 (in place). */
    private val spring = Spring.snappy()
    private val driver = SpringDriver(spring, { showMotion() }, { settle() })
    private var popping = false

    /** The last touch Up's time, until that touch's click has run. */
    private val lastUp = LastUp()
    private val clearUp = Runnable { lastUp.clear() }

    private var backCallback: OnBackInvokedCallback? = null
    private var backRegistered = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // As the gallery's release: out of screenshots and recents unless a local test build
        // opts in.
        if (!BuildConfig.ALLOW_SCREENSHOTS) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE,
            )
        }
        // As the gallery's host: no content capture of the page's text.
        getSystemService(ContentCaptureManager::class.java)?.setContentCaptureEnabled(false)
        systemDark = isSystemDark(resources.configuration)
        edgeToEdge()

        shellUi = Ui(this, Tokens.colors(dark))
        root = LinearLayout(this)
        root.orientation = LinearLayout.VERTICAL
        // As the gallery's host, which gives autofill an empty structure: no view of any page
        // is in the app's autofill structure. The fields' own gate is FieldEditText's
        // getAutofillType.
        root.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        stack = StackLayout(this)
        root.addView(stack, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        footer = Footer(window, shellUi)
        root.addView(
            footer.view,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        shellUi.bind { root.setBackgroundColor(shellUi.colors.background) }
        dim = DimView(this)
        dim.setBackgroundColor(Color.BLACK)
        dim.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        root.setOnApplyWindowInsetsListener { v, insets ->
            val bars = insets.getInsets(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
            val ime = insets.getInsets(WindowInsets.Type.ime())
            v.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime.bottom))
            WindowInsets.CONSUMED
        }

        val home = HomePage(this, Ui(this, Tokens.colors(dark)))
        pages.add(home)
        stack.addView(
            home.view,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        setContentView(root)
        footer.start()
        syncBarIcons()
    }

    // As the gallery's host (HostActivity, Clipboard.clearExpired): a sensitive clip whose 60 s
    // passed while the app could not read the clipboard is cleared here, on any page.
    override fun onResume() {
        super.onResume()
        SensitiveClipboard.clearIfDue(applicationContext)
    }

    // The clipboard can be read only with the window focus, which may come after onResume.
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) SensitiveClipboard.clearIfDue(applicationContext)
    }

    override fun onDestroy() {
        driver.cancel()
        footer.stop()
        super.onDestroy()
    }

    // configChanges keeps the activity: colours and text sizes are re-applied instead.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        systemDark = isSystemDark(newConfig)
        applyTheme()
    }

    fun chooseTheme(mode: ThemeMode) {
        if (mode == themeMode) return
        themeMode = mode
        applyTheme()
    }

    private fun applyTheme() {
        val colors = Tokens.colors(dark)
        shellUi.apply(colors)
        for (p in pages) p.ui.apply(colors)
        syncBarIcons()
    }

    /** Pushes the page [make] builds, with a [Ui] of its own. */
    fun push(make: (Ui) -> Page) {
        // Taken before the page is built: a slow build must not change where the motion counts
        // from.
        val since = lastUp.since(StackRules.Start.TAP)
        if (driver.running) finishMotion()
        val under = pages.last()
        val page = make(Ui(this, Tokens.colors(dark)))
        pages.add(page)
        under.view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        (dim.parent as? ViewGroup)?.removeView(dim)
        stack.addView(
            dim,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        stack.addView(
            page.view,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        dim.visibility = View.VISIBLE
        popping = false
        spring.position = widthDp()
        spring.velocity = 0f
        spring.target = 0f
        showMotion()
        stack.blocking = true
        driver.start(since)
        syncBack()
    }

    /**
     * Pops the top page; nothing at the root. Returns whether there was one to pop. [start]:
     * a tap (the top bar's Back button) or Back (the key or gesture).
     */
    fun pop(start: StackRules.Start = StackRules.Start.TAP): Boolean {
        if (pages.size < 2 || popping) return false
        val under = pages[pages.size - 2]
        under.view.visibility = View.VISIBLE
        dim.visibility = View.VISIBLE
        popping = true
        spring.target = widthDp()
        showMotion()
        stack.blocking = true
        driver.start(lastUp.since(start))
        return true
    }

    private fun widthDp(): Float = stack.width / shellUi.density

    /** Applies the spring's x to the top page, the shift and the dim to the one below. */
    private fun showMotion() {
        val w = widthDp()
        if (pages.size < 2 || w <= 0f) return
        val d = shellUi.density
        val x = spring.position
        val cover = StackRules.cover(x, w)
        pages.last().view.translationX = x * d
        pages[pages.size - 2].view.translationX = -UNDER_SHIFT * w * cover * d
        dim.alpha = DIM * cover
    }

    private fun settle() {
        stack.blocking = false
        val under = pages[pages.size - 2]
        if (popping) {
            popping = false
            val top = pages.removeAt(pages.size - 1)
            stack.removeView(top.view)
            top.onRemoved()
            under.view.translationX = 0f
            under.view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
            stack.removeView(dim)
            if (pages.size > 1) {
                // The dim goes back under the new top page, hidden while it is at rest.
                stack.addView(dim, stack.childCount - 1)
                dim.visibility = View.INVISIBLE
                pages[pages.size - 2].view.visibility = View.INVISIBLE
            }
            syncBack()
        } else {
            // Covered: not drawn and not reachable, as the gallery parks it.
            under.view.visibility = View.INVISIBLE
            dim.visibility = View.INVISIBLE
        }
    }

    /** Ends a push or pop in motion at once (a new push arrived). */
    private fun finishMotion() {
        driver.cancel()
        spring.position = spring.target
        spring.velocity = 0f
        showMotion()
        settle()
    }

    // Back: the OnBackInvokedCallback from API 33 (enableOnBackInvokedCallback), registered
    // only while there is a page to pop, so the root's Back is the system's.
    private fun syncBack() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val want = StackRules.consumesBack(pages.size)
        if (want == backRegistered) return
        val cb = backCallback
            ?: OnBackInvokedCallback { pop(StackRules.Start.BACK) }.also { backCallback = it }
        if (want) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                cb,
            )
        } else {
            onBackInvokedDispatcher.unregisterOnBackInvokedCallback(cb)
        }
        backRegistered = want
    }

    // API 30–32 only: from 33 Back reaches the callback above.
    @Deprecated("Back before API 33")
    override fun onBackPressed() {
        if (StackRules.consumesBack(pages.size)) {
            // Consumed even while that page already pops.
            pop(StackRules.Start.BACK)
        } else {
            @Suppress("DEPRECATION")
            super.onBackPressed()
        }
    }

    // A push or pop started by a tap counts from the touch's Up, as the gallery's frame clock
    // counts from the event being dispatched, so its first frame already moves. A click runs
    // just after its Up: View.onTouchEvent posts its PerformClick to the main looper during
    // super.dispatchTouchEvent (or runs it there when the post fails), so the Up's time is
    // kept until then and cleared by a message posted after super returns, which the looper
    // runs after the click. A later keyboard or accessibility click then has no Up, and steps
    // by 0 on its first frame as the gallery's does. Key events are not recorded: the
    // gallery's key events carry no time.
    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        val up = ev.actionMasked == MotionEvent.ACTION_UP
        if (up) lastUp.record(eventNanos(ev))
        val handled = super.dispatchTouchEvent(ev)
        if (up) root.post(clearUp)
        return handled
    }

    @Suppress("DEPRECATION")
    private fun edgeToEdge() {
        window.setDecorFitsSystemWindows(false)
        // Bars over the page with no colour of their own, as the gallery's.
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        window.isNavigationBarContrastEnforced = false
    }

    /** The bars' icons follow the page's theme, as the gallery host's `syncBarIcons`. */
    private fun syncBarIcons() {
        val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
            WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (dark) 0 else mask, mask)
    }

    private fun isSystemDark(c: Configuration): Boolean =
        (c.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES

    private companion object {
        const val UNDER_SHIFT = 0.25f
        const val DIM = 0.3f
    }
}

/**
 * The black dim over the page below. Its alpha moves every frame of a push or pop; a plain view
 * reports overlapping rendering, so the renderer would draw it through an offscreen layer the
 * size of the screen on each of those frames. One opaque colour fill cannot overlap itself, so
 * it says so, and the alpha is applied to the fill directly (still a render property: no
 * re-recording, no layout).
 */
private class DimView(context: Context) : View(context) {
    override fun hasOverlappingRendering(): Boolean = false
}

/** The page stack. While a page slides, touches are swallowed (the gallery blocks them too). */
private class StackLayout(context: Context) : FrameLayout(context) {
    var blocking = false

    override fun onInterceptTouchEvent(ev: MotionEvent): Boolean = blocking

    @Suppress("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean = blocking
}
