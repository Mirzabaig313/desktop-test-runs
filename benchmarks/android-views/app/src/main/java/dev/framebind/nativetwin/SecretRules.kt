package dev.framebind.nativetwin

object PlatformIds {
    const val MENU_COPY = 16908321
    const val MENU_CUT = 16908320
    const val MENU_SHARE = 16908341

    const val A11Y_COPY = 0x4000
    const val A11Y_CUT = 0x10000

    const val KEYCODE_ENTER = 66
    const val KEYCODE_NUMPAD_ENTER = 160
    const val KEY_DOWN = 0
    const val KEY_UP = 1

    const val VISIBLE = 0
}

enum class MenuDecision {
    PLATFORM,

    REFUSE,

    SENSITIVE_COPY,
}

object TextGate {
    private fun secret(field: Field) = field.kind == FieldKind.SECRET

    fun onMenuItem(id: Int, field: Field, revealed: Boolean): MenuDecision = when {
        !secret(field) -> MenuDecision.PLATFORM
        id == PlatformIds.MENU_COPY ->
            if (field.allowCopy && revealed) MenuDecision.SENSITIVE_COPY else MenuDecision.REFUSE
        id == PlatformIds.MENU_CUT || id == PlatformIds.MENU_SHARE -> MenuDecision.REFUSE
        else -> MenuDecision.PLATFORM
    }

    fun menuItemsToRemove(field: Field, revealed: Boolean): List<Int> =
        MENU_ITEMS.filter { onMenuItem(it, field, revealed) == MenuDecision.REFUSE }

    fun refusesAccessibility(action: Int, field: Field, revealed: Boolean): Boolean {
        val item = when (action) {
            PlatformIds.A11Y_COPY -> PlatformIds.MENU_COPY
            PlatformIds.A11Y_CUT -> PlatformIds.MENU_CUT
            else -> return false
        }
        return onMenuItem(item, field, revealed) == MenuDecision.REFUSE
    }

    fun consumeLongPress(field: Field, hasSelection: Boolean): Boolean =
        secret(field) && hasSelection

    fun consumeMouseMove(field: Field, isMouseMove: Boolean, hasSelection: Boolean): Boolean =
        secret(field) && isMouseMove && hasSelection

    private val MENU_ITEMS =
        listOf(PlatformIds.MENU_COPY, PlatformIds.MENU_CUT, PlatformIds.MENU_SHARE)
}

class SensitiveClip {
    private var stamp = NONE
    private var copiedAtMs = 0L

    val dueAtMs: Long? get() = if (stamp == NONE) null else copiedAtMs + CLEAR_AFTER_MS

    fun copied(stamp: Long, nowMs: Long) {
        if (stamp == NONE) return
        this.stamp = stamp
        copiedAtMs = nowMs
    }

    fun shouldClear(currentStamp: Long?, nowMs: Long): Boolean {
        val due = dueAtMs ?: return false
        if (nowMs < due || currentStamp == null) return false
        val ours = currentStamp == stamp
        stamp = NONE
        return ours
    }

    companion object {
        const val CLEAR_AFTER_MS = 60_000L
        private const val NONE = 0L
    }
}

enum class MaskTrigger {
    FOCUS_LOST,
    FOCUS_GAINED,
    PRESS_INSIDE,
    PRESS_OUTSIDE,
    WINDOW_HIDDEN,
    WINDOW_SHOWN,
}

object MaskRule {
    fun masks(t: MaskTrigger): Boolean =
        t == MaskTrigger.FOCUS_LOST || t == MaskTrigger.PRESS_OUTSIDE ||
            t == MaskTrigger.WINDOW_HIDDEN

    fun focus(hasFocus: Boolean) =
        if (hasFocus) MaskTrigger.FOCUS_GAINED else MaskTrigger.FOCUS_LOST

    fun press(inside: Boolean) = if (inside) MaskTrigger.PRESS_INSIDE else MaskTrigger.PRESS_OUTSIDE

    fun window(visibility: Int) =
        if (visibility == PlatformIds.VISIBLE) {
            MaskTrigger.WINDOW_SHOWN
        } else {
            MaskTrigger.WINDOW_HIDDEN
        }
}
