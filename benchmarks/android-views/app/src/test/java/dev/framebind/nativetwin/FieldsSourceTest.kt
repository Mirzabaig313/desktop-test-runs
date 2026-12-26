package dev.framebind.nativetwin

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Fields page's strings, sizes and field settings against the framework's sources
 * (fields.rs, the field widget, button.rs, the Android host's ime/mod.rs). Sources are compared as
 * [RepoSource.code]: no comments, no white space, so a reformat passes and a quote left in
 * a comment does not. It runs when the twin's tests run; see [RepoSource] for what Gradle
 * does not rerun.
 */
class FieldsSourceTest {
    private val fields by lazy { RepoSource.code("crates/framebind-gallery/src/fields.rs") }
    private val eye by lazy { RepoSource.code("crates/framebind-widgets/src/field/eye.rs") }
    private val button by lazy { RepoSource.code("crates/framebind-widgets/src/button.rs") }
    private val ime by lazy { RepoSource.read("crates/framebind-android/src/ime/mod.rs") }

    /** [code] holds [fragment] once squeezed the same way. */
    private fun has(code: String, fragment: String) {
        val f = RepoSource.squeeze(fragment)
        assertTrue("missing: $f", code.contains(f))
    }

    @Test
    fun squeeze_drops_comments_and_white_space_but_not_strings() {
        val code = RepoSource.squeeze("let a = f( \"x y\", // \"gone\"\n '@', )/* \"z\" */;")
        assertEquals("leta=f(\"x y\",'@');", code)
    }

    /**
     * What the frozen twin still mirrors of fields.rs: the error line, the six fields' labels (their
     * placeholders), the buttons' words and the echo format. The page's title and card headings are
     * not compared any more: the gallery's Fields page moved on in redesign task 14 (a large
     * title and three sections under `section(..)`, and four more fields in States), and this
     * twin is frozen at its old page (`benchmarks/README.md`).
     */
    @Test
    fun strings_match_fields_rs() {
        val t = FieldsText
        has(fields, "EMAIL_ERROR: &str = \"${t.EMAIL_ERROR}\";")
        val labels = listOf("Name", "Email", "Password", "Note", "Code", "Nickname")
        assertEquals(labels, Field.entries.map { it.placeholder })
        for (label in labels) has(fields, ".placeholder(\"$label\")")
        has(fields, "button(\"${t.CONTINUE}\")")
        has(fields, "if on.get() { \"${t.DISABLE}\" } else { \"${t.ENABLE}\" }")
        has(fields, "\"name {} · email {} <{}> · note {}\"")
    }

    @Test
    fun eye_strings_match_eye_rs() {
        has(eye, "DEFAULT_REVEAL_LABEL: &str = \"${Field.PASSWORD.revealLabel}\";")
        has(eye, "DEFAULT_SHOW: &str = \"${FieldsText.SHOW}\";")
        has(eye, "DEFAULT_HIDE: &str = \"${FieldsText.HIDE}\";")
    }

    @Test
    fun sizes_match_the_sources() {
        has(fields, "const NOTE_DROP_DP: f32 = 360.0 - (MIN_TOUCH_DP + SPACE.s);")
        val drop = 360f - (Tokens.MIN_TOUCH_DP + Tokens.space.s)
        assertEquals(drop, FieldsText.NOTE_DROP_DP, 0f)
        val note = chain("Note")
        val lines = ".multiline(${FieldsText.NOTE_MIN_LINES},Some(${FieldsText.NOTE_MAX_LINES}))"
        assertTrue(note, note.contains(lines))
        has(button, "DISABLED_OPACITY: f32 = ${FieldsText.DISABLED_OPACITY};")
    }

    /**
     * The builder chain of the field whose placeholder is [placeholder]: from its
     * `text_field(` or `secret_field(` to the `;` or `,` that ends the expression.
     */
    private fun chain(placeholder: String): String {
        val at = fields.indexOf(".placeholder(\"$placeholder\")")
        assertTrue("no field $placeholder in fields.rs", at >= 0)
        val start =
            maxOf(fields.lastIndexOf("text_field(", at), fields.lastIndexOf("secret_field(", at))
        var depth = 0
        var i = start
        var inString = false
        while (i < fields.length) {
            val c = fields[i]
            if (inString) {
                if (c == '\\') i++ else if (c == '"') inString = false
            } else when (c) {
                '"' -> inString = true
                '(', '[', '{' -> depth++
                ')', ']', '}' -> if (--depth < 0) break
                ';', ',' -> if (depth == 0) break
            }
            i++
        }
        return fields.substring(start, i)
    }

    /** The field the chain builds, read as the widget reads its settings (field/input.rs). */
    private fun fieldOf(chain: String): Map<String, Any?> {
        val secret = chain.startsWith("secret_field(")
        val kind = when {
            secret -> FieldKind.SECRET
            chain.contains(".multiline(") -> FieldKind.MULTILINE
            chain.contains(".kind(InputKind::Email)") -> FieldKind.EMAIL
            else -> FieldKind.TEXT
        }
        val action = when {
            chain.contains(".on_enter(EnterAction::Next,") -> EnterAction.NEXT
            chain.contains(".on_enter(EnterAction::Done,") -> EnterAction.DONE
            else -> EnterAction.DEFAULT
        }
        // The widget's default: sentences for plain text (one line or several), none for the
        // other kinds and for a secret.
        val caps = Regex("""\.capitalize\(Capitalize::(\w+)\)""").find(chain)?.groupValues?.get(1)
        val capitalize = when {
            secret -> Capitalize.NONE
            caps != null -> Capitalize.valueOf(caps.uppercase())
            kind == FieldKind.TEXT || kind == FieldKind.MULTILINE -> Capitalize.SENTENCES
            else -> Capitalize.NONE
        }
        val reveal = Regex("""\.reveal_label\("([^"]*)"\)""").find(chain)?.groupValues?.get(1)
        return mapOf(
            "kind" to kind,
            "action" to action,
            "capitalize" to capitalize,
            "revealLabel" to if (secret) reveal ?: Field.PASSWORD.revealLabel else null,
            "allowCopy" to !chain.contains(".allow_copy(false)"),
        )
    }

    @Test
    fun each_fields_settings_match_its_builder_in_fields_rs() {
        for (f in Field.entries) {
            val ours = mapOf(
                "kind" to f.kind,
                "action" to f.action,
                "capitalize" to f.capitalize,
                "revealLabel" to f.revealLabel,
                "allowCopy" to f.allowCopy,
            )
            assertEquals(f.name, fieldOf(chain(f.placeholder)), ours)
        }
        // The page order: the placeholders appear in fields.rs in the enum's order.
        val order = Field.entries.map { fields.indexOf(".placeholder(\"${it.placeholder}\")") }
        assertEquals(order.sorted(), order)
    }

    /** `pub const NAME: i32 = <hex or decimal>;` in ime/mod.rs. */
    private fun imeConst(name: String): Int {
        val m = Regex("""pub const $name: i32 = (0x[0-9a-fA-F_]+|\d+);""").find(ime)
            ?: error("no const $name in ime/mod.rs")
        val v = m.groupValues[1].replace("_", "")
        return if (v.startsWith("0x")) v.substring(2).toLong(16).toInt() else v.toInt()
    }

    @Test
    fun editor_constants_match_ime_rs() {
        val c = EditorConfig
        assertEquals(imeConst("TYPE_CLASS_TEXT"), c.TYPE_CLASS_TEXT)
        assertEquals(imeConst("TYPE_TEXT_FLAG_CAP_WORDS"), c.CAP_WORDS)
        assertEquals(imeConst("TYPE_TEXT_FLAG_CAP_SENTENCES"), c.CAP_SENTENCES)
        assertEquals(imeConst("TYPE_TEXT_FLAG_MULTI_LINE"), c.MULTI_LINE)
        assertEquals(imeConst("TYPE_TEXT_FLAG_NO_SUGGESTIONS"), c.NO_SUGGESTIONS)
        assertEquals(imeConst("TYPE_TEXT_VARIATION_EMAIL_ADDRESS"), c.EMAIL_ADDRESS)
        assertEquals(imeConst("TYPE_TEXT_VARIATION_PASSWORD"), c.PASSWORD)
        assertEquals(imeConst("TYPE_TEXT_VARIATION_VISIBLE_PASSWORD"), c.VISIBLE_PASSWORD)
        assertEquals(imeConst("IME_ACTION_UNSPECIFIED"), c.ACTION_UNSPECIFIED)
        assertEquals(imeConst("IME_ACTION_NEXT"), c.ACTION_NEXT)
        assertEquals(imeConst("IME_ACTION_DONE"), c.ACTION_DONE)
        assertEquals(imeConst("IME_FLAG_NO_PERSONALIZED_LEARNING"), c.NO_PERSONALIZED_LEARNING)
        assertEquals(imeConst("IME_FLAG_NO_FULLSCREEN"), c.NO_FULLSCREEN)
        assertEquals(imeConst("IME_FLAG_NO_EXTRACT_UI"), c.NO_EXTRACT_UI)
        assertEquals(imeConst("IME_FLAG_NO_ENTER_ACTION"), c.NO_ENTER_ACTION)
    }

    @Test
    fun each_field_asks_for_the_gallery_hosts_keyboard() {
        // What crates/framebind-android/src/ime/mod.rs `editor_info` gives for each field's config.
        val c = EditorConfig
        val base = c.NO_EXTRACT_UI or c.NO_FULLSCREEN
        assertEquals(c.TYPE_CLASS_TEXT or c.CAP_WORDS, c.inputType(Field.NAME, revealed = false))
        assertEquals(base or c.ACTION_NEXT, c.imeOptions(Field.NAME))
        // Email: no capitals (the default for a kind other than text).
        val email = c.TYPE_CLASS_TEXT or c.EMAIL_ADDRESS
        assertEquals(email, c.inputType(Field.EMAIL, revealed = false))
        assertEquals(base or c.ACTION_NEXT, c.imeOptions(Field.EMAIL))
        // Password and code: no suggestions, no learning, the visible variation while shown.
        for (f in listOf(Field.PASSWORD, Field.CODE)) {
            val masked = c.TYPE_CLASS_TEXT or c.PASSWORD or c.NO_SUGGESTIONS
            val shown = c.TYPE_CLASS_TEXT or c.VISIBLE_PASSWORD or c.NO_SUGGESTIONS
            assertEquals(masked, c.inputType(f, revealed = false))
            assertEquals(shown, c.inputType(f, revealed = true))
        }
        val secret = base or c.NO_PERSONALIZED_LEARNING
        assertEquals(secret or c.ACTION_DONE, c.imeOptions(Field.PASSWORD))
        assertEquals(secret or c.ACTION_UNSPECIFIED, c.imeOptions(Field.CODE))
        // Note: several lines, sentences (the default for plain text), Enter types a newline.
        val note = c.TYPE_CLASS_TEXT or c.MULTI_LINE or c.CAP_SENTENCES
        assertEquals(note, c.inputType(Field.NOTE, revealed = false))
        assertEquals(base or c.NO_ENTER_ACTION, c.imeOptions(Field.NOTE))
        // Nickname: plain text, sentences, no action of its own.
        val nickname = c.TYPE_CLASS_TEXT or c.CAP_SENTENCES
        assertEquals(nickname, c.inputType(Field.NICKNAME, revealed = false))
        assertEquals(base or c.ACTION_UNSPECIFIED, c.imeOptions(Field.NICKNAME))
    }
}
