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

enum class TypeRole { TITLE, HEADLINE, BODY, LABEL, CAPTION;

    fun style(): TypeStyle = when (this) {
        TITLE -> Tokens.type.title
        HEADLINE -> Tokens.type.headline
        BODY -> Tokens.type.body
        LABEL -> Tokens.type.label
        CAPTION -> Tokens.type.caption
    }
}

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

enum class ButtonVariant { FILLED, TONAL, TEXT }

class Ui(val context: Context, colors: Colors) {
    var colors: Colors = colors
        private set

    var generation = 0
        private set

    private val bindings = ArrayList<() -> Unit>()

    val density: Float get() = context.resources.displayMetrics.density

    fun dp(v: Float): Int = (v * density + 0.5f).toInt()

    fun bind(f: () -> Unit) {
        bindings.add(f)
        f()
    }

    fun apply(colors: Colors) {
        this.colors = colors
        generation++
        for (b in bindings) b()
    }

    fun style(tv: TextView, role: TypeRole, color: ColorRole) {
        val s = role.style()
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
            addState(intArrayOf(android.R.attr.state_focused), pill(rest, c.primary))
            addState(intArrayOf(), pill(rest))
        }
    }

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

    fun cardHeader(parent: ViewGroup, title: String, status: String): TextView {
        val row = row(Tokens.space.s)
        row.addView(text(title, TypeRole.HEADLINE))
        val s = text(status, TypeRole.CAPTION, ColorRole.ON_SURFACE_MUTED, oneLine = true)
        s.gravity = Gravity.END
        row.addView(s, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        parent.addView(row)
        return s
    }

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

    fun countLine(content: String): TextView {
        val tv = text(content, TypeRole.TITLE)
        tv.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        return tv
    }

    fun spacer(): View = View(context).apply {
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        layoutParams = LinearLayout.LayoutParams(0, 0, 1f)
    }
}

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
