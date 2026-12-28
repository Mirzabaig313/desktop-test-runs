package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

private const val BACK_ICON_DP = 20f

@Composable
fun BackBar(title: String, onBack: () -> Unit) {
    Row(
        Modifier.padding(horizontal = Tokens.space.l.dp, vertical = Tokens.space.s.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.m.dp),
    ) {
        IconButton(onClick = onBack) {
            LucideIcon(Lucide.ARROW_LEFT, BACK_ICON_DP.dp, AppTheme.colors.primary, "Back")
        }
        Text(title, style = MaterialTheme.typography.titleMedium)
    }
}
