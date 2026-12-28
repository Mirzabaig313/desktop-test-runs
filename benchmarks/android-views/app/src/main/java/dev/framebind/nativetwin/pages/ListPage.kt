package dev.framebind.nativetwin.pages

import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.AbsListView
import android.widget.BaseAdapter
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import dev.framebind.nativetwin.ColorRole
import dev.framebind.nativetwin.Item
import dev.framebind.nativetwin.ListModel
import dev.framebind.nativetwin.MainActivity
import dev.framebind.nativetwin.Page
import dev.framebind.nativetwin.R
import dev.framebind.nativetwin.SwipeRow
import dev.framebind.nativetwin.Tokens
import dev.framebind.nativetwin.TypeRole
import dev.framebind.nativetwin.Ui

/** The gallery's List page, with the platform `ListView` and 72 dp rows. */
class ListPage(app: MainActivity, ui: Ui) : Page(ui), SwipeRow.Host {
    override val view: LinearLayout = ui.column()

    private val items: ArrayList<Item> = ListModel.items()
    private var tapped = ListModel.NONE
    private val rowHeight = ui.dp(ListModel.ROW_HEIGHT_DP)
    private val header: TextView
    private val list = ListView(app)
    private val adapter = Adapter()

    override val deleteAction = AccessibilityNodeInfo.AccessibilityAction(
        R.id.action_delete,
        app.getString(R.string.action_delete),
    )

    init {
        view.addView(ui.topBar("List") { app.pop() })
        header = ui.text(headerLine(), TypeRole.CAPTION, ColorRole.ON_SURFACE_MUTED, oneLine = true)
        header.setPadding(ui.dp(Tokens.space.l), 0, ui.dp(Tokens.space.l), ui.dp(Tokens.space.s))
        header.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        view.addView(header)

        list.divider = null
        list.dividerHeight = 0
        list.selector = ColorDrawable(Color.TRANSPARENT)
        list.cacheColorHint = Color.TRANSPARENT
        list.isVerticalScrollBarEnabled = false
        list.adapter = adapter
        view.addView(list, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        ui.bind {
            view.setBackgroundColor(ui.colors.background)
            adapter.notifyDataSetChanged()
        }
    }

    private fun headerLine(): String = ListModel.headerLine(items.size, tapped)

    override fun tapRow(id: Int) {
        tapped = id
        header.text = headerLine()
    }

    override fun deleteRow(id: Int) {
        if (ListModel.remove(items, id)) {
            header.text = headerLine()
            adapter.notifyDataSetChanged()
        }
    }

    override fun onRemoved() {
        items.clear()
    }

    private inner class Adapter : BaseAdapter() {
        override fun getCount(): Int = items.size

        override fun getItem(position: Int): Item = items[position]

        override fun getItemId(position: Int): Long = items[position].id.toLong()

        override fun hasStableIds(): Boolean = true

        override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
            val row = convertView as? SwipeRow ?: SwipeRow(parent.context, ui, this@ListPage).also {
                it.layoutParams =
                    AbsListView.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, rowHeight)
            }
            row.bind(items[position])
            return row
        }
    }
}
