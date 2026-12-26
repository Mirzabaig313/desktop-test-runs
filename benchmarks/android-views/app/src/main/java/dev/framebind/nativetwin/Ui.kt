package dev.framebind.nativetwin

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView

/** The gallery's `TypeRole`. */
enum class TypeRole { TITLE, HEADLINE, BODY, LABEL, CAPTION;

    fun style(): TypeStyle = when (this) {
        TITLE -> Tokens.type.title
        HEADLINE -> Tokens.type.headline
        BODY -> Tokens.type.body
        LABEL -> Tokens.type.label
        CAPTION -> Tokens.type.caption
    }
}

/** The gallery's `ColorRole`, the roles the twin uses. */
enum class ColorRole {
    BACKGROUND, SURFACE, SURFACE_PRESSED, ON_SURFACE, ON_SURFACE_MUTED, PRIMARY, ON_PRIMARY,
    OUTLINE, DANGER;

    fun of(c: Colors): Int = when (this) {
        BACKGROUND -> c.background
        SURFACE -> c.surface
        SURFACE_PRESSED -> c.surfacePressed
        ON_SURFACE -> c.onSurface
        ON_SURFACE_MUTED -> c.onSurfaceMuted
        PRIMARY -> c.primary
        ON_PRIMARY -> c.onPrimary
        OUTLINE -> c.outline
        DANGER -> c.danger
    }
}

/** The gallery's `ButtonVariant`. */
enum class ButtonVariant { FILLED, TONAL, TEXT }

/**
 * Builders matching the gallery's widgets (crates/framebind-widgets: button.rs, containers.rs;
 * crates/framebind-gallery/src/lib.rs: top bar, card header, count line), one per page.
 *
 * Colours and text sizes are applied through [bind]: each binding runs once when the view is
 * built and again on [apply] (a theme switch, a font scale or density change), never per frame.
 * Rows of a list are not bound here (they are recycled); they compare [generation] on bind.
 */
class Ui(val context: Context, colors: Colors) {
    var colors: Colors = colors
        private set

    /** Bumped on every [apply], so recycled views can tell their colours are stale. */
    var generation = 0
        private set

    private val bindings = ArrayList<() -> Unit>()

    val density: Float get() = context.resources.displayMetrics.density

    fun dp(v: Float): Int = (v * density + 0.5f).toInt()

    /** Runs [f] now and on every [apply]. */
    fun bind(f: () -> Unit) {
        bindings.add(f)
        f()
    }

    /** New colours (or a new configuration): runs every binding. */
    fun apply(colors: Colors) {
        this.colors = colors
        generation++
        for (b in bindings) b()
    }

    /**
     * Sets [tv]'s size, line height and colour for [role] and [color], from the current
     * configuration.
     */
    fun style(tv: TextView, role: TypeRole, color: ColorRole) {
        val s = role.style()
        // One typeface for every role: the system default sans-serif, the family the gallery's
        // system-font lookup maps. Without this a TextView takes the device-default theme's
        // text appearance, a vendor family on some phones, and a Button another one again.
        tv.typeface = Typeface.DEFAULT
        tv.letterSpacing = 0f
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, s.size)
        val metrics = context.resources.displayMetrics
        tv.setLineHeight(
            TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, s.size * s.lineHeight, metrics)
                .toInt(),
        )
        tv.setTextColor(color.of(colors))
    }

    fun text(
        content: CharSequence,
        role: TypeRole = TypeRole.BODY,
        color: ColorRole = ColorRole.ON_SURFACE,
        oneLine: Boolean = false,
    ): TextView {
        val tv = TextView(context)
        tv.includeFontPadding = false
        tv.text = content
        if (oneLine) {
            tv.isSingleLine = true
            tv.ellipsize = TextUtils.TruncateAt.END
        }
        bind { style(tv, role, color) }
        return tv
    }

    /** A pill, as the gallery's `Visual::radii([RADIUS.full; 4])`. */
    private fun pill(color: Int, stroke: Int = Color.TRANSPARENT): GradientDrawable =
        GradientDrawable().apply {
            cornerRadius = Tokens.radius.full * density
            setColor(color)
            if (stroke != Color.TRANSPARENT) setStroke(dp(2f), stroke)
        }

    private fun buttonBackground(variant: ButtonVariant): Drawable {
        val c = colors
        val (rest, pressed) = when (variant) {
            ButtonVariant.FILLED -> c.primaryFill to c.primaryPressed
            ButtonVariant.TONAL -> c.surfacePressed to c.outline
            ButtonVariant.TEXT -> Color.TRANSPARENT to c.surfacePressed
        }
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), pill(pressed))
            // The gallery's focus ring (keyboard focus only).
            addState(intArrayOf(android.R.attr.state_focused), pill(rest, c.primary))
            addState(intArrayOf(), pill(rest))
        }
    }

    /**
     * A pill button with a label: Label type, 16 dp side padding, 48 dp minimum height, the
     * variant's colours and pressed colour. A platform `Button` with the theme's look reset
     * (no all caps, no minimum width, no press elevation), so it is laid out as the gallery's.
     */
    fun button(
        label: String,
        variant: ButtonVariant = ButtonVariant.FILLED,
        onTap: (() -> Unit)?,
    ): Button {
        val b = Button(context)
        b.text = label
        b.isAllCaps = false
        b.stateListAnimator = null
        b.elevation = 0f
        b.includeFontPadding = false
        b.isSingleLine = true
        b.gravity = Gravity.CENTER
        b.minWidth = 0
        b.minimumWidth = 0
        b.minHeight = dp(Tokens.MIN_TOUCH_DP)
        b.minimumHeight = dp(Tokens.MIN_TOUCH_DP)
        b.setPadding(dp(Tokens.space.l), 0, dp(Tokens.space.l), 0)
        if (onTap != null) b.setOnClickListener { onTap() } else b.isEnabled = false
        val labelColor =
            if (variant == ButtonVariant.FILLED) ColorRole.ON_PRIMARY else ColorRole.PRIMARY
        bind {
            style(b, TypeRole.LABEL, labelColor)
            b.background = buttonBackground(variant)
        }
        return b
    }

    fun column(gapDp: Float = 0f): LinearLayout = Flex(context, LinearLayout.VERTICAL, dp(gapDp))

    fun row(gapDp: Float = 0f): LinearLayout =
        Flex(context, LinearLayout.HORIZONTAL, dp(gapDp)).apply {
            gravity = Gravity.CENTER_VERTICAL
        }

    /** A raised surface: Surface colour, `RADIUS.l` corners, an elevation shadow, 16 dp padding. */
    fun card(gapDp: Float = Tokens.space.s): LinearLayout {
        val card = column(gapDp)
        val pad = dp(Tokens.space.l)
        card.setPadding(pad, pad, pad, pad)
        card.elevation = 2f * density
        bind {
            card.background = GradientDrawable().apply {
                cornerRadius = Tokens.radius.l * density
                setColor(this@Ui.colors.surface)
            }
        }
        return card
    }

    /**
     * A card's title (Headline) with a short muted Caption status on the right, cut to one
     * line.
     */
    fun cardHeader(parent: ViewGroup, title: String, status: String): TextView {
        val row = row(Tokens.space.s)
        row.addView(text(title, TypeRole.HEADLINE))
        val s = text(status, TypeRole.CAPTION, ColorRole.ON_SURFACE_MUTED, oneLine = true)
        s.gravity = Gravity.END
        row.addView(s, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        parent.addView(row)
        return s
    }

    /**
     * A page's top bar: a Tonal Back button and the Headline title, 16 × 8 dp padding, 12 dp
     * gap.
     */
    fun topBar(title: String, onBack: () -> Unit): LinearLayout {
        val bar = row(Tokens.space.m)
        bar.setPadding(
            dp(Tokens.space.l),
            dp(Tokens.space.s),
            dp(Tokens.space.l),
            dp(Tokens.space.s),
        )
        bar.addView(button("Back", ButtonVariant.TONAL, onBack))
        bar.addView(text(title, TypeRole.HEADLINE))
        return bar
    }

    /**
     * A count in Title type that services announce when it changes (the gallery's
     * `count_line`).
     */
    fun countLine(content: String): TextView {
        val tv = text(content, TypeRole.TITLE)
        tv.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        return tv
    }

    /** Empty space that takes what the siblings leave in a row. */
    fun spacer(): View = View(context).apply {
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        layoutParams = LinearLayout.LayoutParams(0, 0, 1f)
    }
}

/**
 * A `LinearLayout` with a gap between children, as the gallery's `row(...).gap(..)` and
 * `column(...).gap(..)`: each child after the first gets the gap as its leading margin.
 */
private class Flex(context: Context, orientation: Int, private val gap: Int) :
    LinearLayout(context) {
    init {
        this.orientation = orientation
    }

    override fun addView(child: View, index: Int, params: ViewGroup.LayoutParams) {
        val lp = params as? LinearLayout.LayoutParams ?: generateLayoutParams(params)
        if (childCount > 0 && gap > 0) {
            if (orientation == VERTICAL) lp.topMargin = gap else lp.marginStart = gap
        }
        super.addView(child, index, lp)
    }

    override fun generateLayoutParams(p: ViewGroup.LayoutParams): LinearLayout.LayoutParams =
        if (p is MarginLayoutParams) LinearLayout.LayoutParams(p) else LinearLayout.LayoutParams(p)

    override fun generateDefaultLayoutParams(): LinearLayout.LayoutParams =
        if (orientation == VERTICAL) {
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        } else {
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }
}
