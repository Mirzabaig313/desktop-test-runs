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

enum class ThemeMode {
    SYSTEM, LIGHT, DARK;

    fun isDark(systemDark: Boolean): Boolean = when (this) {
        SYSTEM -> systemDark
        LIGHT -> false
        DARK -> true
    }
}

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

    private val spring = Spring.snappy()
    private val driver = SpringDriver(spring, { showMotion() }, { settle() })
    private var popping = false

    private val lastUp = LastUp()
    private val clearUp = Runnable { lastUp.clear() }

    private var backCallback: OnBackInvokedCallback? = null
    private var backRegistered = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!BuildConfig.ALLOW_SCREENSHOTS) {
            window.setFlags(
                WindowManager.LayoutParams.FLAG_SECURE,
                WindowManager.LayoutParams.FLAG_SECURE,
            )
        }
        getSystemService(ContentCaptureManager::class.java)?.setContentCaptureEnabled(false)
        systemDark = isSystemDark(resources.configuration)
        edgeToEdge()

        shellUi = Ui(this, Tokens.colors(dark))
        root = LinearLayout(this)
        root.orientation = LinearLayout.VERTICAL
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

    override fun onResume() {
        super.onResume()
        SensitiveClipboard.clearIfDue(applicationContext)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) SensitiveClipboard.clearIfDue(applicationContext)
    }

    override fun onDestroy() {
        driver.cancel()
        footer.stop()
        super.onDestroy()
    }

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

    fun push(make: (Ui) -> Page) {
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
                stack.addView(dim, stack.childCount - 1)
                dim.visibility = View.INVISIBLE
                pages[pages.size - 2].view.visibility = View.INVISIBLE
            }
            syncBack()
        } else {
            under.view.visibility = View.INVISIBLE
            dim.visibility = View.INVISIBLE
        }
    }

    private fun finishMotion() {
        driver.cancel()
        spring.position = spring.target
        spring.velocity = 0f
        showMotion()
        settle()
    }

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

    @Deprecated("Back before API 33")
    override fun onBackPressed() {
        if (StackRules.consumesBack(pages.size)) {
            pop(StackRules.Start.BACK)
        } else {
            @Suppress("DEPRECATION")
            super.onBackPressed()
        }
    }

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
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        window.isNavigationBarContrastEnforced = false
    }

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

private class DimView(context: Context) : View(context) {
    override fun hasOverlappingRendering(): Boolean = false
}

private class StackLayout(context: Context) : FrameLayout(context) {
    var blocking = false

    override fun onInterceptTouchEvent(ev: MotionEvent): Boolean = blocking

    @Suppress("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean = blocking
}
