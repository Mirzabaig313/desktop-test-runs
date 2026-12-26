package dev.framebind.nativetwin.pages

import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.ScrollView
import dev.framebind.nativetwin.ButtonVariant
import dev.framebind.nativetwin.ColorRole
import dev.framebind.nativetwin.FlowLayout
import dev.framebind.nativetwin.MainActivity
import dev.framebind.nativetwin.Page
import dev.framebind.nativetwin.ThemeMode
import dev.framebind.nativetwin.Tokens
import dev.framebind.nativetwin.TypeRole
import dev.framebind.nativetwin.Ui

/**
 * The home screen (crates/framebind-gallery/src/home.rs): the header, then the Pages, Counter,
 * Buttons, Type and Theme cards in a scroll view, 16 dp padding, 12 dp between cards.
 */
class HomePage(private val app: MainActivity, ui: Ui) : Page(ui) {
    override val view: ScrollView = ScrollView(app)

    private var count = 0

    init {
        val column = ui.column(Tokens.space.m)
        val pad = ui.dp(Tokens.space.l)
        column.setPadding(pad, pad, pad, pad)
        column.addView(header())
        column.addView(pagesCard())
        column.addView(counterCard())
        column.addView(buttonsCard())
        column.addView(typeCard())
        column.addView(themeCard())
        // No scrollbar: the gallery draws none (parity; see benchmarks/README.md).
        view.isVerticalScrollBarEnabled = false
        view.addView(
            column,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        ui.bind { view.setBackgroundColor(ui.colors.background) }
    }

    private fun header(): LinearLayout {
        val h = ui.column()
        h.addView(ui.text("Widget gallery", TypeRole.TITLE))
        h.addView(
            ui.text(
                "Scrolling, gestures, motion, text, fields, plugins and drawing",
                TypeRole.CAPTION,
                ColorRole.ON_SURFACE_MUTED,
            ),
        )
        return h
    }

    private fun pagesCard(): LinearLayout {
        val card = ui.card()
        ui.cardHeader(card, "Pages", "each has a Back button")
        val flow = FlowLayout(app, ui.dp(Tokens.space.s))
        for (title in PAGES) {
            flow.addView(ui.button(title, ButtonVariant.TONAL) { open(title) })
        }
        card.addView(flow)
        return card
    }

    private fun open(title: String) {
        when (title) {
            "List" -> app.push { ListPage(app, it) }
            "Fields" -> app.push { FieldsPage(app, it) }
            // The pages of plan tasks 6a to 6d (and the Text half of 6b) are not built: each
            // opens a page with its top bar only.
            else -> app.push { PendingPage(app, it, title) }
        }
    }

    private fun counterCard(): LinearLayout {
        val card = ui.card()
        ui.cardHeader(card, "Counter", "a signal, no rebuild")
        val row = ui.row(Tokens.space.s)
        val line = ui.countLine("0")
        row.addView(line)
        row.addView(ui.spacer())
        row.addView(
            ui.button("+1", ButtonVariant.FILLED) {
                if (count < Int.MAX_VALUE) count++
                line.text = count.toString()
            },
        )
        row.addView(
            ui.button("Reset", ButtonVariant.TONAL) {
                count = 0
                line.text = "0"
            },
        )
        card.addView(row)
        return card
    }

    private fun buttonsCard(): LinearLayout {
        val card = ui.card()
        val status = ui.cardHeader(card, "Buttons", "tapped: none yet")
        val row = ui.row(Tokens.space.s)
        for ((name, variant) in listOf(
            "Filled" to ButtonVariant.FILLED,
            "Tonal" to ButtonVariant.TONAL,
            "Text" to ButtonVariant.TEXT,
        )) {
            val line = "tapped: $name"
            row.addView(ui.button(name, variant) { status.text = line })
        }
        card.addView(row)
        return card
    }

    private fun typeCard(): LinearLayout {
        val card = ui.card(Tokens.space.xs)
        card.addView(ui.text("Title 22", TypeRole.TITLE))
        card.addView(ui.text("Headline 18", TypeRole.HEADLINE))
        card.addView(
            ui.text(
                "Body 16: a longer sentence wraps onto the next line when it reaches the edge of " +
                    "the card, and breaks only between words.",
                TypeRole.BODY,
            ),
        )
        card.addView(ui.text("Label 14", TypeRole.LABEL))
        card.addView(
            ui.text(
                "Caption 12, cut to one line: whatever does not fit at the end of this line is " +
                    "replaced with an ellipsis.",
                TypeRole.CAPTION,
                ColorRole.ON_SURFACE_MUTED,
                oneLine = true,
            ),
        )
        return card
    }

    private fun themeCard(): LinearLayout {
        val card = ui.card()
        val status = ui.cardHeader(card, "Theme", "")
        val row = ui.row(Tokens.space.s)
        val modes = listOf(
            "Follow system" to ThemeMode.SYSTEM,
            "Light" to ThemeMode.LIGHT,
            "Dark" to ThemeMode.DARK,
        )
        for ((name, mode) in modes) {
            val b = ui.button(name, ButtonVariant.TONAL) { app.chooseTheme(mode) }
            // Selected is for accessibility services only, as in the gallery: the button's
            // background has no selected state, so nothing changes on screen.
            ui.bind { b.isSelected = app.themeMode == mode }
            row.addView(b)
        }
        card.addView(row)
        // Re-run on every theme change (a choice here, or the system's).
        ui.bind {
            val shown = if (app.dark) "dark" else "light"
            val system = if (app.systemDark) "dark" else "light"
            status.text = "system $system, showing $shown"
        }
        return card
    }

    private companion object {
        val PAGES = arrayOf(
            "List", "Gestures", "Motion", "Text", "Fields", "Plugins", "Drawing", "Widgets",
        )
    }
}
