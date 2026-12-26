package dev.framebind.nativetwin

// What may leave a field, the sensitive clip's clear, and when a shown secret masks again, as
// plain Kotlin (no android.* imports) so the JVM tests run them. FieldEditText and FieldsPage
// only forward the platform's calls here.

/**
 * The platform values the rules take, written out so this file needs no android.* import.
 * SecretRulesTest and FieldsRulesTest compare each with android.jar's constant.
 */
object PlatformIds {
    /** `android.R.id.copy`, `cut` and `shareText`: the text menu's items. */
    const val MENU_COPY = 16908321
    const val MENU_CUT = 16908320
    const val MENU_SHARE = 16908341

    /** `AccessibilityNodeInfo.ACTION_COPY` and `ACTION_CUT`. */
    const val A11Y_COPY = 0x4000
    const val A11Y_CUT = 0x10000

    /** `KeyEvent.KEYCODE_ENTER`, `KEYCODE_NUMPAD_ENTER`, `ACTION_DOWN`, `ACTION_UP`. */
    const val KEYCODE_ENTER = 66
    const val KEYCODE_NUMPAD_ENTER = 160
    const val KEY_DOWN = 0
    const val KEY_UP = 1

    /** `View.VISIBLE`. */
    const val VISIBLE = 0
}

/** What a field does with a text-menu item (or the shortcut and accessibility action behind it). */
enum class MenuDecision {
    /** The platform's own handling. */
    PLATFORM,

    /** Nothing happens: the item is refused. */
    REFUSE,

    /** The twin puts the selection on the clipboard as a sensitive clip, cleared after 60 s. */
    SENSITIVE_COPY,
}

/**
 * What may leave a field (crates/framebind-widgets/src/field/input.rs `menu`, and
 * android/host Clipboard.kt for how a secret is copied). A plain field leaves everything to
 * the platform. A secret never cuts, never shares and is never dragged (the gallery has no
 * Share and no drag); a masked one never copies; a shown one copies only as a sensitive clip;
 * a field with copy refused (the code) never copies at all.
 */
object TextGate {
    private fun secret(field: Field) = field.kind == FieldKind.SECRET

    fun onMenuItem(id: Int, field: Field, revealed: Boolean): MenuDecision = when {
        !secret(field) -> MenuDecision.PLATFORM
        id == PlatformIds.MENU_COPY ->
            if (field.allowCopy && revealed) MenuDecision.SENSITIVE_COPY else MenuDecision.REFUSE
        id == PlatformIds.MENU_CUT || id == PlatformIds.MENU_SHARE -> MenuDecision.REFUSE
        else -> MenuDecision.PLATFORM
    }

    /** The text-menu items to drop from a field's toolbars, in a fixed order. */
    fun menuItemsToRemove(field: Field, revealed: Boolean): List<Int> =
        MENU_ITEMS.filter { onMenuItem(it, field, revealed) == MenuDecision.REFUSE }

    /**
     * An accessibility copy or cut that is refused before it reaches the menu item. A shown
     * password's copy goes on, to [onMenuItem], which makes the sensitive clip.
     */
    fun refusesAccessibility(action: Int, field: Field, revealed: Boolean): Boolean {
        val item = when (action) {
            PlatformIds.A11Y_COPY -> PlatformIds.MENU_COPY
            PlatformIds.A11Y_CUT -> PlatformIds.MENU_CUT
            else -> return false
        }
        return onMenuItem(item, field, revealed) == MenuDecision.REFUSE
    }

    /**
     * A long press is taken (not passed to the editor) on a secret with a selection: the
     * platform's editor drags a selection out of the field from a long press inside it, with
     * no menu item on the way. Without a selection the platform selects a word as usual.
     */
    fun consumeLongPress(field: Field, hasSelection: Boolean): Boolean =
        secret(field) && hasSelection

    /** A mouse move is taken on a secret with a selection: the editor's other drag start. */
    fun consumeMouseMove(field: Field, isMouseMove: Boolean, hasSelection: Boolean): Boolean =
        secret(field) && isMouseMove && hasSelection

    private val MENU_ITEMS =
        listOf(PlatformIds.MENU_COPY, PlatformIds.MENU_CUT, PlatformIds.MENU_SHARE)
}

/**
 * The sensitive clip waiting to be cleared (android/host Clipboard.kt): cleared after
 * [CLEAR_AFTER_MS] only while the clipboard still holds that clip, recognised by the system's
 * timestamp of it, never by its text. Keeps no text.
 */
class SensitiveClip {
    private var stamp = NONE
    private var copiedAtMs = 0L

    /** When the clip is due to be cleared; null with none waiting. */
    val dueAtMs: Long? get() = if (stamp == NONE) null else copiedAtMs + CLEAR_AFTER_MS

    /** A sensitive copy was made; [stamp] is its `ClipDescription.getTimestamp()` (0: unknown). */
    fun copied(stamp: Long, nowMs: Long) {
        if (stamp == NONE) return
        this.stamp = stamp
        copiedAtMs = nowMs
    }

    /**
     * Whether to clear the clipboard now. [currentStamp] is the clipboard's clip's timestamp,
     * null when the clipboard cannot be read (the app is not focused): the clip stays waiting.
     * A different clip means the user copied something since: it stays, and ours is forgotten.
     */
    fun shouldClear(currentStamp: Long?, nowMs: Long): Boolean {
        val due = dueAtMs ?: return false
        if (nowMs < due || currentStamp == null) return false
        val ours = currentStamp == stamp
        stamp = NONE
        return ours
    }

    companion object {
        /** Clipboard.kt's `SENSITIVE_CLEAR_MS`. */
        const val CLEAR_AFTER_MS = 60_000L
        private const val NONE = 0L
    }
}

/** What happened around a shown secret (field/eye.rs `mask_when_unused`). */
enum class MaskTrigger {
    FOCUS_LOST,
    FOCUS_GAINED,
    PRESS_INSIDE,
    PRESS_OUTSIDE,
    WINDOW_HIDDEN,
    WINDOW_SHOWN,
}

/** A shown secret masks when the focus leaves it, a press lands outside, or the window hides. */
object MaskRule {
    fun masks(t: MaskTrigger): Boolean =
        t == MaskTrigger.FOCUS_LOST || t == MaskTrigger.PRESS_OUTSIDE ||
            t == MaskTrigger.WINDOW_HIDDEN

    fun focus(hasFocus: Boolean) =
        if (hasFocus) MaskTrigger.FOCUS_GAINED else MaskTrigger.FOCUS_LOST

    fun press(inside: Boolean) = if (inside) MaskTrigger.PRESS_INSIDE else MaskTrigger.PRESS_OUTSIDE

    /** A window visibility (`View.VISIBLE`, `INVISIBLE`, `GONE`). */
    fun window(visibility: Int) =
        if (visibility == PlatformIds.VISIBLE) {
            MaskTrigger.WINDOW_SHOWN
        } else {
            MaskTrigger.WINDOW_HIDDEN
        }
}
