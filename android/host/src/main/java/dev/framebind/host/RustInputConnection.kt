package dev.framebind.host

import android.os.Bundle
import android.os.Handler
import android.text.TextUtils
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.CompletionInfo
import android.view.inputmethod.CorrectionInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputContentInfo

/**
 * The keyboard's line to the focused field, which lives in Rust. It implements
 * [InputConnection] directly rather than extending `BaseInputConnection`, so there is no hidden
 * `Editable` holding a copy of the text (a password among it): every edit goes to
 * [RustBridge.nativeImeEdit] and every query to [RustBridge.nativeImeText].
 *
 * `afterCall` runs after each call with whether a frame is wanted; it schedules the frame and
 * drains the requests the call queued. `isCurrent` says whether this is still the connection
 * [view] last handed out. Calls come on the UI thread ([getHandler] is null).
 *
 * Rust edits whichever field has the focus now, so a connection that was closed (focus moved
 * and input restarted) does nothing at all: it must not act on the next field.
 */
class RustInputConnection(
    private val view: View,
    private val host: () -> Long,
    private val afterCall: (Boolean) -> Unit,
    private val isCurrent: (RustInputConnection) -> Boolean,
) : InputConnection {
    /** Open `beginBatchEdit`s, for [endBatchEdit]'s answer; Rust keeps its own count. */
    private var batch = 0
    private var closed = false
    /** Key codes whose press Rust did not take, so their release goes on too. */
    private val passedKeys = mutableSetOf<Int>()
    /**
     * Hands a key on along the platform's normal path for a keyboard's key (through the view
     * root, so Back reaches the back dispatcher). Creating it needs no editor of its own.
     */
    private val passOn by lazy { BaseInputConnection(view, false) }

    private fun edit(op: Int, text: String? = null, a: Int = 0, b: Int = 0): Boolean {
        val h = host()
        if (closed || h == 0L) return false
        val wanted = RustBridge.nativeImeEdit(h, op, text, a, b)
        afterCall(wanted)
        return wanted
    }

    private fun query(which: Int, n: Int): String? {
        val h = host()
        if (closed || h == 0L) return null
        val text = RustBridge.nativeImeText(h, which, n)
        afterCall(false)
        return text
    }

    override fun getTextBeforeCursor(n: Int, flags: Int): CharSequence? = query(TEXT_BEFORE, n)

    override fun getTextAfterCursor(n: Int, flags: Int): CharSequence? = query(TEXT_AFTER, n)

    override fun getSelectedText(flags: Int): CharSequence? = query(TEXT_SELECTED, 0)

    override fun getCursorCapsMode(reqModes: Int): Int {
        val before = getTextBeforeCursor(CAPS_CONTEXT, 0) ?: return 0
        return TextUtils.getCapsMode(before, before.length, reqModes)
    }

    /** No extracted text: the field asks for no extract UI, and its text stays in Rust. */
    override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText? = null

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean =
        edit(OP_DELETE_SURROUNDING, a = beforeLength, b = afterLength)

    override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean =
        edit(OP_DELETE_SURROUNDING_CODE_POINTS, a = beforeLength, b = afterLength)

    override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean =
        edit(OP_COMPOSE, text?.toString(), newCursorPosition)

    override fun setComposingRegion(start: Int, end: Int): Boolean =
        edit(OP_COMPOSE_REGION, a = start, b = end)

    override fun finishComposingText(): Boolean = edit(OP_FINISH_COMPOSING)

    override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean =
        edit(OP_COMMIT, text?.toString(), newCursorPosition)

    override fun commitCompletion(text: CompletionInfo?): Boolean = false

    override fun commitCorrection(correctionInfo: CorrectionInfo?): Boolean = false

    override fun setSelection(start: Int, end: Int): Boolean =
        edit(OP_SET_SELECTION, a = start, b = end)

    override fun performEditorAction(editorAction: Int): Boolean = edit(OP_ACTION, a = editorAction)

    override fun performContextMenuAction(id: Int): Boolean {
        val action = when (id) {
            android.R.id.cut -> MENU_CUT
            android.R.id.copy -> MENU_COPY
            android.R.id.paste -> MENU_PASTE
            android.R.id.selectAll -> MENU_SELECT_ALL
            else -> return false
        }
        return edit(OP_MENU, a = action)
    }

    override fun beginBatchEdit(): Boolean {
        if (!edit(OP_BEGIN_BATCH)) return false
        batch++
        return true
    }

    /** True while an outer batch is still open. */
    override fun endBatchEdit(): Boolean {
        edit(OP_END_BATCH)
        if (batch > 0) batch--
        return batch > 0
    }

    /**
     * Presses go to Rust as soft keys (a soft Up or Down stays in the field), with their
     * repeats marked. One it does not take (Back, Escape), and that key's release, go on to
     * the platform marked `FLAG_SOFT_KEYBOARD`, which [HostActivity.onKeyDown] then leaves alone,
     * so Rust never sees the same key twice. A dead key goes to Rust as it came (its
     * `COMBINING_ACCENT` kept), which composes it with the next key.
     */
    override fun sendKeyEvent(event: KeyEvent): Boolean {
        val h = host()
        if (closed || h == 0L) return false
        when (event.action) {
            KeyEvent.ACTION_DOWN -> {
                val result = RustBridge.nativeKey(
                    h, event.keyCode, event.metaState, event.getUnicodeChar(event.metaState),
                    event.repeatCount > 0, true,
                )
                val handled = (result and RustBridge.KEY_HANDLED) != 0
                afterCall((result and RustBridge.KEY_FRAME) != 0)
                if (!handled) {
                    passedKeys.add(event.keyCode)
                    passOn(event)
                }
            }
            KeyEvent.ACTION_UP -> if (passedKeys.remove(event.keyCode)) passOn(event)
        }
        return true
    }

    private fun passOn(event: KeyEvent) {
        passOn.sendKeyEvent(KeyEvent.changeFlags(event, event.flags or KeyEvent.FLAG_SOFT_KEYBOARD))
    }

    override fun clearMetaKeyStates(states: Int): Boolean = false

    override fun reportFullscreenMode(enabled: Boolean): Boolean = false

    override fun performPrivateCommand(action: String?, data: Bundle?): Boolean = false

    override fun requestCursorUpdates(cursorUpdateMode: Int): Boolean = false

    override fun getHandler(): Handler? = null

    /**
     * Finishes composing, as `BaseInputConnection` does, but only while this is still the view's
     * connection: after a restart the old one is closed once the new one exists, and the
     * focused field is then another one.
     */
    override fun closeConnection() {
        if (closed) return
        if (isCurrent(this)) edit(OP_FINISH_COMPOSING)
        closed = true
        batch = 0
        passedKeys.clear()
    }

    override fun commitContent(
        inputContentInfo: InputContentInfo,
        flags: Int,
        opts: Bundle?,
    ): Boolean = false

    companion object {
        /** `nativeImeEdit` op codes; `framebind-android`'s `ime::OP_*` match them. */
        const val OP_COMMIT = 0
        const val OP_COMPOSE = 1
        const val OP_COMPOSE_REGION = 2
        const val OP_FINISH_COMPOSING = 3
        const val OP_DELETE_SURROUNDING = 4
        const val OP_DELETE_SURROUNDING_CODE_POINTS = 5
        const val OP_SET_SELECTION = 6
        const val OP_BEGIN_BATCH = 7
        const val OP_END_BATCH = 8
        /** `a` is the `EditorInfo.IME_ACTION_*`. */
        const val OP_ACTION = 9
        /** `a` is a `MENU_*` value. */
        const val OP_MENU = 10
        /** A new connection: finish composing and close any batch the old one left open. */
        const val OP_RESET = 11

        const val MENU_CUT = 0
        const val MENU_COPY = 1
        const val MENU_PASTE = 2
        const val MENU_SELECT_ALL = 3

        /** `nativeImeText` queries; `ime::TEXT_*` match them. */
        const val TEXT_BEFORE = 0
        const val TEXT_AFTER = 1
        const val TEXT_SELECTED = 2

        /** How far back [getCursorCapsMode] looks for the start of a sentence. */
        private const val CAPS_CONTEXT = 256
    }
}
