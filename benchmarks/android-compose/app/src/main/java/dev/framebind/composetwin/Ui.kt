package dev.framebind.composetwin

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

enum class ButtonVariant { FILLED, TONAL, TEXT }

private val ButtonPadding = PaddingValues(horizontal = Tokens.space.l.dp)

private val ButtonShape = RoundedCornerShape(Tokens.radius.m.dp)

@Composable
fun AppButton(
    label: String,
    variant: ButtonVariant,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val c = AppTheme.colors
    val m = modifier.heightIn(min = Tokens.MIN_TOUCH_DP.dp)
    val text: @Composable () -> Unit = { Text(label, maxLines = 1) }
    when (variant) {
        ButtonVariant.FILLED -> Button(
            onClick = onClick,
            enabled = enabled,
            modifier = m,
            shape = ButtonShape,
            colors = ButtonDefaults.buttonColors(
                containerColor = c.primaryFill,
                contentColor = c.onPrimary,
            ),
            contentPadding = ButtonPadding,
        ) { text() }
        ButtonVariant.TONAL -> FilledTonalButton(
            onClick = onClick,
            enabled = enabled,
            modifier = m,
            shape = ButtonShape,
            colors = ButtonDefaults.filledTonalButtonColors(
                containerColor = c.tonalFill,
                contentColor = c.primary,
            ),
            border = BorderStroke(1.dp, c.outline),
            contentPadding = ButtonPadding,
        ) { text() }
        ButtonVariant.TEXT -> TextButton(
            onClick = onClick,
            enabled = enabled,
            modifier = m,
            shape = ButtonShape,
            colors = ButtonDefaults.textButtonColors(contentColor = c.primary),
            contentPadding = ButtonPadding,
        ) { text() }
    }
}

@Composable
fun AppCard(
    gap: Float = Tokens.space.s,
    padding: Float = Tokens.space.l,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = AppTheme.colors
    Card(
        shape = RoundedCornerShape(Tokens.radius.l.dp),
        colors = CardDefaults.cardColors(containerColor = c.surface, contentColor = c.onSurface),
        elevation = CardDefaults.cardElevation(defaultElevation = 0.dp),
        border = BorderStroke(1.dp, c.separator),
    ) {
        Column(
            Modifier.padding(padding.dp),
            verticalArrangement = Arrangement.spacedBy(gap.dp),
            content = content,
        )
    }
}

@Composable
fun EdgeCard(
    gap: Float,
    lines: @Composable ColumnScope.() -> Unit,
    rows: @Composable ColumnScope.() -> Unit,
) {
    AppCard(gap = 0f, padding = 0f) {
        Column(
            Modifier.padding(Tokens.space.l.dp),
            verticalArrangement = Arrangement.spacedBy(gap.dp),
            content = lines,
        )
        HorizontalDivider(color = AppTheme.colors.separator)
        rows()
    }
}

@Composable
fun CardHeader(title: String, status: String) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        Text(
            status,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.bodySmall,
            color = AppTheme.colors.onSurfaceMuted,
            textAlign = TextAlign.End,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
