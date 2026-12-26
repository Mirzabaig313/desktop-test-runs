package dev.framebind.composetwin

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/**
 * The Pull to refresh screen (crates/framebind-gallery/src/lists/refresh.rs): the List page's rows
 * (title and subtitle) in a `LazyColumn` inside Material's `PullToRefreshBox`, under a line that
 * counts the refreshes that ended and a button that starts one. A refresh loads nothing: it lasts
 * [ListsLook.REFRESH_DEMO_MS].
 *
 * The indicator is Material's own with its own sizes and motion; only its two colours are Soft's
 * (the sheet material and the accent, which the gallery's indicator takes).
 */
@Composable
fun RefreshScreen() {
    var refreshing by remember { mutableStateOf(false) }
    var ended by remember { mutableIntStateOf(0) }
    LaunchedEffect(refreshing) {
        if (refreshing) {
            delay(ListsLook.REFRESH_DEMO_MS)
            ended += 1
            refreshing = false
        }
    }
    val pull = rememberPullToRefreshState()
    Column(Modifier.fillMaxSize()) {
        ListsBar(ListsLook.REFRESH_TITLE)
        RefreshStatus(ended, refreshing) { refreshing = true }
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = { refreshing = true },
            modifier = Modifier.weight(1f).fillMaxWidth(),
            state = pull,
            indicator = {
                PullToRefreshDefaults.Indicator(
                    state = pull,
                    isRefreshing = refreshing,
                    modifier = Modifier.align(Alignment.TopCenter),
                    containerColor = AppTheme.colors.sheet,
                    color = AppTheme.colors.primary,
                )
            },
        ) {
            LazyColumn(Modifier.fillMaxSize()) {
                items(ListData.ITEMS) { index -> TwoLineRow(index + 1) }
            }
        }
    }
}

/** The count of the refreshes that ended, and the button, which is off while one runs. */
@Composable
private fun RefreshStatus(ended: Int, refreshing: Boolean, start: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = Tokens.space.l.dp, vertical = Tokens.space.s.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            ListsLook.refreshCount(ended),
            Modifier.weight(1f),
            style = MaterialTheme.typography.bodySmall,
            color = AppTheme.colors.onSurfaceMuted,
        )
        AppButton(ListsLook.REFRESH_NOW, ButtonVariant.TONAL, start, enabled = !refreshing)
    }
}
