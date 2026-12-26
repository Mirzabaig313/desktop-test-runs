package dev.framebind.composetwin

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/**
 * The List page, pushed over a tab (crates/framebind-gallery/src/list.rs, the Soft tree): the
 * standard bar with Back, a search field, four filter chips, and 10,000 rows of 68 dp in a
 * `LazyColumn` keyed by the row's number. A swipe to the right deletes a row and shows a snackbar
 * whose Undo puts it back; a long press selects a row, a tap toggles it while any row is selected,
 * and Back (the system's and the bar's arrow) clears the selection before it pops.
 *
 * The state is a [ListModel] value in this screen's composition, so it is made when the page opens
 * and dropped when Back takes the page away, as the gallery frees a popped screen's scope.
 */
@Composable
fun ListScreen(onBack: () -> Unit) {
    var model by remember { mutableStateOf(ListModel()) }
    var search by remember { mutableStateOf("") }
    val visible = remember(model.filter, model.query, model.deleted) { model.visible() }
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val back = { if (model.selecting) model = model.clearSelection() else onBack() }
    // This page owns Back: the shell's handler is off while the List shows.
    BackHandler(onBack = back)
    val delete = { id: Int ->
        if (!model.isDeleted(id)) {
            model = model.delete(id)
            scope.launch {
                snackbar.currentSnackbarData?.dismiss()
                val answer = snackbar.showSnackbar(
                    ListText.deleted(id), ListText.UNDO, duration = SnackbarDuration.Long,
                )
                if (answer == SnackbarResult.ActionPerformed) model = model.restore(id)
            }
        }
    }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            BackBar(ListText.TITLE, back)
            Box(Modifier.padding(horizontal = Tokens.space.l.dp, vertical = Tokens.space.xs.dp)) {
                SoftSearchField(
                    search,
                    { search = it; model = model.withQuery(it) },
                    label = ListText.SEARCH_LABEL,
                    placeholder = ListData.SEARCH_PLACEHOLDER,
                )
            }
            FilterChips(model.filter) { model = model.withFilter(it) }
            // No scrollbar: a LazyColumn draws none, as the gallery.
            LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
                items(visible.size, key = { visible[it] }) { index ->
                    val id = visible[index]
                    ListRow(
                        id,
                        selected = model.isSelected(id),
                        selecting = model.selecting,
                        onToggle = { model = model.toggle(it) },
                        onSelect = { model = model.select(it) },
                        onDelete = delete,
                    )
                }
            }
        }
        SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
    }
}

/** The chips: one chosen of four, 16 dp from the edge (12 dp and the 4 dp the focus ring takes). */
@Composable
private fun FilterChips(chosen: ListFilter, onChoose: (ListFilter) -> Unit) {
    Row(
        Modifier
            .semantics { contentDescription = ListText.CHIPS_LABEL }
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = Tokens.space.l.dp),
        horizontalArrangement = Arrangement.spacedBy(ChipTokens.GAP.dp),
    ) {
        for (filter in ListFilter.entries) {
            SoftChip(filter.label, selected = chosen == filter, onClick = { onChoose(filter) })
        }
    }
}

/** How a row is drawn: the List page's own values, or the glass page's group. Lengths in dp. */
@Immutable
internal class RowLook(
    val height: Float = ListGeometry.rowHeight(twoLines = true),
    /** The row's fill at rest; null is the page's background. */
    val fill: Color? = null,
    val separatorInset: Float = ListTokens.SEPARATOR_INSET,
    val separator: Boolean = true,
)

/** The List page's own look, one object for every row. */
private val PageRow = RowLook()

/**
 * One row: Material's `SwipeToDismissBox` over a Danger-coloured backing, right swipe only,
 * committing past 40% of the width (swipe/mod.rs). The row is deleted once it has slid out.
 */
@Composable
internal fun ListRow(
    id: Int,
    selected: Boolean,
    selecting: Boolean,
    onToggle: (Int) -> Unit,
    onSelect: (Int) -> Unit,
    onDelete: (Int) -> Unit,
    look: RowLook = PageRow,
) {
    val state = rememberSwipeToDismissBoxState(
        positionalThreshold = { width -> ListModel.commitDistance(width) },
    )
    // The settled value, not the current one: the current value follows the closest anchor
    // while the finger still drags, the settled one changes once the row has slid out.
    val settled = state.settledValue
    LaunchedEffect(settled) {
        if (settled == SwipeToDismissBoxValue.StartToEnd) onDelete(id)
    }
    val danger = AppTheme.colors.danger
    SwipeToDismissBox(
        state = state,
        backgroundContent = { Box(Modifier.fillMaxSize().background(danger)) },
        enableDismissFromEndToStart = false,
    ) {
        RowContent(id, selected, selecting, onToggle, onSelect, onDelete, look)
    }
}

/**
 * The gallery's `row_content`: an avatar with the two initials (a check while selected), the
 * title (Body at 500, one line) and the subtitle (Caption, muted, one line), and the time at the
 * end, with 16 dp at the sides, 12 dp between the parts and a 1 dp separator along the bottom from
 * 16 dp in. No fill at rest, the page background; a selected row is on `AccentTint`.
 *
 * To services the row is one node named by its title alone ("Row 3": `compare.sh` finds it by
 * that name), with a Delete action; a click toggles its selection always, a tap only while a row
 * is selected, as the gallery's.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun RowContent(
    id: Int,
    selected: Boolean,
    selecting: Boolean,
    onToggle: (Int) -> Unit,
    onSelect: (Int) -> Unit,
    onDelete: (Int) -> Unit,
    look: RowLook,
) {
    val c = AppTheme.colors
    val title = ListData.title(id)
    Box(
        Modifier
            .fillMaxWidth()
            .background(look.fill ?: c.background)
            .background(if (selected) c.accentTint else Color.Transparent)
            .combinedClickable(
                onClick = { if (selecting) onToggle(id) },
                onLongClick = { onSelect(id) },
            )
            .clearAndSetSemantics {
                contentDescription = title
                role = Role.Button
                this.selected = selected
                onClick { onToggle(id); true }
                onLongClick("Select") { onSelect(id); true }
                customActions = listOf(
                    CustomAccessibilityAction(ListText.DELETE_LABEL) { onDelete(id); true },
                )
            },
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = look.height.dp)
                .padding(horizontal = ListTokens.ROW_PADDING.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(ListTokens.LEADING_GAP.dp),
        ) {
            Avatar(ListData.initials(id), selected = selected)
            Column(Modifier.weight(1f)) {
                Text(
                    title,
                    style = MaterialTheme.typography.bodyLarge,
                    fontWeight = FontWeight(ListTokens.TITLE_WEIGHT),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    ListData.subtitle(id),
                    style = MaterialTheme.typography.bodySmall,
                    color = c.onSurfaceMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Text(
                ListData.timeText(id),
                style = MaterialTheme.typography.bodySmall,
                color = c.onSurfaceMuted,
                maxLines = 1,
            )
        }
        if (look.separator) {
            HorizontalDivider(
                Modifier.align(Alignment.BottomStart).padding(start = look.separatorInset.dp),
                thickness = 1.dp,
                color = c.separator,
            )
        }
    }
}
