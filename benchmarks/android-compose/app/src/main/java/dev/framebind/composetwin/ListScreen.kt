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

/** The gallery's List page. */
@Composable
fun ListScreen(onBack: () -> Unit) {
    var model by remember { mutableStateOf(ListModel()) }
    var search by remember { mutableStateOf("") }
    val visible = remember(model.filter, model.query, model.deleted) { model.visible() }
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val back = { if (model.selecting) model = model.clearSelection() else onBack() }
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

@Immutable
internal class RowLook(
    val height: Float = ListGeometry.rowHeight(twoLines = true),
    val fill: Color? = null,
    val separatorInset: Float = ListTokens.SEPARATOR_INSET,
    val separator: Boolean = true,
)

private val PageRow = RowLook()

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
