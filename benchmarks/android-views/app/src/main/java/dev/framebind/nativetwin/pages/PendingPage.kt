package dev.framebind.nativetwin.pages

import android.widget.LinearLayout
import dev.framebind.nativetwin.MainActivity
import dev.framebind.nativetwin.Page
import dev.framebind.nativetwin.Ui

/** A page that is not built here: its top bar only. */
class PendingPage(app: MainActivity, ui: Ui, title: String) : Page(ui) {
    override val view: LinearLayout = ui.column()

    init {
        view.addView(ui.topBar(title) { app.pop() })
        ui.bind { view.setBackgroundColor(ui.colors.background) }
    }
}
