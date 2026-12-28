package dev.framebind.composetwin

import android.graphics.RenderEffect
import android.graphics.Shader
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import kotlinx.coroutines.launch

/** The gallery's List page in its Glass look. */
@Composable
fun GlassScreen() {
    var model by remember { mutableStateOf(ListModel()) }
    val entries = remember(model.deleted) { GlassEntries(model.visible()) }
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val list = rememberLazyListState()
    val page = rememberGraphicsLayer()
    val owner = LocalOnBackPressedDispatcherOwner.current
    BackHandler(enabled = model.selecting) { model = model.clearSelection() }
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
    val sides = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
    val system = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    val barBottom = max(GlassTokens.BAR_BOTTOM.dp, system)
    val room = barBottom + GlassTokens.BAR_HEIGHT.dp
    val background = AppTheme.colors.background
    Column(Modifier.fillMaxSize().windowInsetsPadding(sides)) {
        BackBar(ListText.TITLE) { owner?.onBackPressedDispatcher?.onBackPressed() }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            LazyColumn(
                Modifier
                    .fillMaxSize()
                    .drawWithContent {
                        page.record {
                            drawRect(background)
                            this@drawWithContent.drawContent()
                        }
                        drawLayer(page)
                    },
                state = list,
                contentPadding = PaddingValues(bottom = room),
            ) {
                items(
                    entries.size,
                    key = { entries.key(it) },
                    contentType = { entries.header(it) != null },
                ) { index ->
                    val header = entries.header(index)
                    if (header != null) {
                        GroupHeader(header.label)
                    } else {
                        val id = entries.row(index)
                        GroupRow(first = entries.isFirst(index), last = entries.isLast(index)) { look ->
                            ListRow(
                                id,
                                selected = model.isSelected(id),
                                selecting = model.selecting,
                                onToggle = { model = model.toggle(it) },
                                onSelect = { model = model.select(it) },
                                onDelete = delete,
                                look = look,
                            )
                        }
                    }
                }
            }
            GlassBar(page, list, Modifier.align(Alignment.BottomCenter).padding(bottom = barBottom))
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).padding(bottom = room))
        }
    }
}

@Composable
private fun GroupHeader(label: String) {
    val inset = Tokens.space.l + GlassTokens.HEADER_INSET
    Box(
        Modifier
            .fillMaxWidth()
            .height(GlassTokens.ROW_HEIGHT.dp)
            .padding(start = inset.dp, end = inset.dp, bottom = GlassTokens.HEADER_GAP.dp),
        contentAlignment = Alignment.BottomStart,
    ) {
        Text(
            label,
            Modifier.semantics { heading() },
            style = MaterialTheme.typography.bodySmall,
            color = AppTheme.colors.onSurfaceMuted,
        )
    }
}

@Composable
private fun GroupRow(first: Boolean, last: Boolean, row: @Composable (RowLook) -> Unit) {
    val fill = AppTheme.colors.surface
    val look = remember(last, fill) {
        RowLook(
            height = GlassTokens.ROW_HEIGHT,
            fill = fill,
            separatorInset = GlassTokens.ROW_PADDING + GlassTokens.AVATAR_SIZE + ListTokens.LEADING_GAP,
            separator = !last,
        )
    }
    val corner = GlassTokens.GROUP_RADIUS.dp
    val inGroup = Modifier.fillMaxWidth().padding(horizontal = Tokens.space.l.dp)
    val shape: Shape? = when {
        first && last -> RoundedCornerShape(corner)
        first -> RoundedCornerShape(topStart = corner, topEnd = corner)
        last -> RoundedCornerShape(bottomStart = corner, bottomEnd = corner)
        else -> null
    }
    Box(if (shape == null) inGroup else inGroup.clip(shape)) { row(look) }
}

@Composable
private fun GlassBar(page: GraphicsLayer, list: LazyListState, modifier: Modifier) {
    val width = GlassModel.barWidth(Tab.entries.size, LocalDensity.current.fontScale)
    Row(
        modifier
            .padding(horizontal = GlassTokens.BAR_SIDE.dp)
            .widthIn(max = width.dp)
            .fillMaxWidth()
            .height(GlassTokens.BAR_HEIGHT.dp)
            .semantics { contentDescription = "Tabs" }
            .clip(CircleShape)
            .blurred(page, list, AppTheme.colors.surface)
            .border(1.dp, RIM, CircleShape)
            .padding(horizontal = PILL_INSET.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (tab in Tab.entries) GlassTab(tab, chosen = tab == Tab.HOME, Modifier.weight(1f))
    }
}

@Composable
private fun GlassTab(tab: Tab, chosen: Boolean, modifier: Modifier) {
    val c = AppTheme.colors
    val color = if (chosen) c.primary else c.onSurface
    Column(
        modifier
            .height(GlassTokens.PILL_HEIGHT.dp)
            .clip(CircleShape)
            .background(if (chosen) c.surfacePressed else Color.Transparent)
            .selectable(selected = chosen, role = Role.Tab, onClick = {}),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        LucideIcon(tab.icon, GlassTokens.ICON.dp, color)
        Text(tab.label, style = style(LABEL), color = color, maxLines = 1)
    }
}

private val LABEL = TypeStyle(GlassTokens.LABEL_SIZE, 1.2f, 600)
private const val PILL_INSET = (GlassTokens.BAR_HEIGHT - GlassTokens.PILL_HEIGHT) / 2

private val RIM = Brush.verticalGradient(listOf(Color.White.copy(alpha = 0.35f), Color.White.copy(alpha = 0.08f)))

private const val TINT_ALPHA = 0.55f

private fun Modifier.blurred(page: GraphicsLayer, list: LazyListState, tint: Color): Modifier {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return background(tint)
    return composed {
        var place by remember { mutableStateOf(Offset.Zero) }
        onPlaced { place = it.positionInParent() }.drawWithCache {
            val radius = GlassModel.blurRadius(GlassTokens.BLUR_SIGMA.dp.toPx())
            val blur = obtainGraphicsLayer().apply {
                renderEffect = RenderEffect
                    .createBlurEffect(radius, radius, Shader.TileMode.CLAMP)
                    .asComposeRenderEffect()
            }
            onDrawBehind {
                list.firstVisibleItemIndex
                list.firstVisibleItemScrollOffset
                blur.record { translate(-place.x, -place.y) { drawLayer(page) } }
                drawLayer(blur)
                drawRect(tint, alpha = TINT_ALPHA)
            }
        }
    }
}
