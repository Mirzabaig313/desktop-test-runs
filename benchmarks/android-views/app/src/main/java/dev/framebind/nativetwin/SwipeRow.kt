package dev.framebind.nativetwin

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Bundle
import android.text.TextUtils
import android.view.Gravity
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs

/**
 * One List row, recycled by the `ListView` (it is its own view holder): a Danger-coloured
 * backing with the content on top, so a swipe shows red behind it, as the gallery's `list_row`.
 *
 * The content is the gallery's `row_content`: a title (Body, one line) and a subtitle (Caption,
 * muted, one line) with 16 × 12 dp padding, a 1 dp Outline divider at the bottom, Surface
 * background and SurfacePressed while pressed. A tap names the row in the page's header.
 *
 * Swipe right to delete is hand-written (the platform has none for list rows; `ItemTouchHelper`
 * is AndroidX), with the rules of swipe/mod.rs in [SwipeDecision]: a horizontal drag past the touch
 * slop is taken from the list, the content follows the finger (`translationX`: no layout), and
 * the release commits or springs back on a [Spring.snappy] spring. Once the content is within
 * half a dp of the edge the row asks [Host.deleteRow].
 *
 * Binding sets the item's prebuilt strings: nothing is allocated per bind, and listeners are set
 * once, here, reading the row's current item.
 */
@SuppressLint("ViewConstructor")
class SwipeRow(context: Context, private val ui: Ui, private val host: Host) :
    FrameLayout(context) {
    interface Host {
        fun tapRow(id: Int)
        fun deleteRow(id: Int)
        val deleteAction: AccessibilityNodeInfo.AccessibilityAction
    }

    /** The item shown; 0 before the first bind. */
    var itemId = 0
        private set

    private val content = LinearLayout(context)
    private val title = TextView(context)
    private val subtitle = TextView(context)
    private val divider = View(context)
    private var themed = -1

    private val density = ui.density
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val decision = SwipeDecision(0f)
    private val driver = SpringDriver(Spring.snappy(), { s -> moved(s) })
    private var tracker: VelocityTracker? = null

    // The gesture, in px from the finger's down; the content's x in dp.
    private var downX = 0f
    private var downY = 0f
    private var dragging = false
    private var claimX = 0f
    private var fromDp = 0f
    private var xDp = 0f
    private var committing = false

    init {
        val body = LinearLayout(context)
        body.orientation = LinearLayout.VERTICAL
        body.gravity = Gravity.CENTER_VERTICAL
        body.setPadding(
            ui.dp(Tokens.space.l),
            ui.dp(Tokens.space.m),
            ui.dp(Tokens.space.l),
            ui.dp(Tokens.space.m),
        )
        for (tv in arrayOf(title, subtitle)) {
            tv.includeFontPadding = false
            tv.isSingleLine = true
            tv.ellipsize = TextUtils.TruncateAt.END
            body.addView(tv)
        }
        content.orientation = LinearLayout.VERTICAL
        content.addView(body, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        content.addView(
            divider,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(1f)),
        )
        // The row is one node: a button named by its title; what is inside is not read again.
        content.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        addView(
            content,
            LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
        )
        isClickable = true
        setOnClickListener { if (itemId != 0) host.tapRow(itemId) }
    }

    /** Shows [item]. A different item drops any swipe in progress (the row was recycled). */
    fun bind(item: Item) {
        if (themed != ui.generation) applyTheme()
        if (item.id != itemId) {
            itemId = item.id
            resetSwipe()
            title.text = item.title
            subtitle.text = item.subtitle
            contentDescription = item.title
        }
    }

    private fun applyTheme() {
        themed = ui.generation
        val c = ui.colors
        background = ColorDrawable(c.danger)
        content.background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), ColorDrawable(c.surfacePressed))
            addState(intArrayOf(), ColorDrawable(c.surface))
        }
        ui.style(title, TypeRole.BODY, ColorRole.ON_SURFACE)
        ui.style(subtitle, TypeRole.CAPTION, ColorRole.ON_SURFACE_MUTED)
        divider.setBackgroundColor(c.outline)
    }

    private fun resetSwipe() {
        driver.cancel()
        dragging = false
        committing = false
        xDp = 0f
        content.translationX = 0f
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        decision.width = w / density
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val t = tracker ?: VelocityTracker.obtain().also { tracker = it }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                t.clear()
                t.addMovement(event)
                downX = event.x
                downY = event.y
                dragging = false
                if (committing) return true
                if (driver.running) {
                    // Caught springing back: grabbed where it is.
                    driver.cancel()
                    startDrag(event.x)
                    return true
                }
            }
            MotionEvent.ACTION_MOVE -> {
                t.addMovement(event)
                if (committing) return true
                if (!dragging) {
                    val dx = event.x - downX
                    if (abs(dx) > slop && abs(dx) > abs(event.y - downY)) {
                        cancelPress(event)
                        startDrag(event.x)
                    }
                }
                if (dragging) {
                    xDp = decision.band(fromDp + (event.x - claimX) / density)
                    content.translationX = xDp * density
                    return true
                }
            }
            MotionEvent.ACTION_UP -> {
                t.addMovement(event)
                if (committing) return true
                if (dragging) {
                    dragging = false
                    t.computeCurrentVelocity(1_000)
                    release(SwipeDecision.capVelocity(t.xVelocity / density), eventNanos(event))
                    return true
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                if (dragging) {
                    dragging = false
                    release(0f, eventNanos(event))
                    return true
                }
            }
        }
        return super.onTouchEvent(event)
    }

    private fun startDrag(x: Float) {
        dragging = true
        claimX = x
        fromDp = decision.unband(xDp)
        parent?.requestDisallowInterceptTouchEvent(true)
    }

    /** The list loses this gesture's tap and press: it is a swipe now. */
    private fun cancelPress(event: MotionEvent) {
        val cancel = MotionEvent.obtain(event)
        cancel.action = MotionEvent.ACTION_CANCEL
        super.onTouchEvent(cancel)
        cancel.recycle()
    }

    /**
     * The finger lifted at [eventNanos]: the spring counts from then, so its first frame moves
     * (as the gallery's).
     */
    private fun release(velocityDp: Float, eventNanos: Long) {
        committing = decision.commits(xDp, velocityDp)
        val s = driver.spring
        s.position = xDp
        s.velocity = velocityDp
        s.target = if (committing) decision.width else 0f
        if (!committing && s.isSettled()) return
        driver.start(eventNanos)
    }

    private fun moved(s: Spring) {
        xDp = s.position
        content.translationX = xDp * density
        if (committing && xDp >= decision.width - SwipeDecision.OUT_DP) {
            driver.cancel()
            committing = false
            // The page removes the item; the list then binds this row to another one.
            host.deleteRow(itemId)
        }
    }

    // A button to services, with Delete as its custom action (the gallery's row has a Delete
    // button beside it). Services cannot swipe; the action deletes at once, with no slide.
    override fun getAccessibilityClassName(): CharSequence = Button::class.java.name

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.addAction(host.deleteAction)
    }

    override fun performAccessibilityAction(action: Int, arguments: Bundle?): Boolean {
        if (action == R.id.action_delete) {
            if (committing || itemId == 0) return false
            host.deleteRow(itemId)
            return true
        }
        return super.performAccessibilityAction(action, arguments)
    }

    override fun onDetachedFromWindow() {
        driver.cancel()
        tracker?.recycle()
        tracker = null
        super.onDetachedFromWindow()
    }
}
