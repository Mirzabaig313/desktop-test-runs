package dev.framebind.composetwin

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp

private const val FOCUSED_BORDER_DP = 2f
private const val SEARCH_GAP_DP = 8f
private const val SEARCH_START_DP = 12f

/**
 * Soft's search field: a 44 dp tall rounded box (12 dp corners) on `Surface` with a 1 dp
 * `FieldBorder` line (2 dp `Primary` while focused), a magnifier before the text and a clear
 * button, a 44 dp square, at the end that is built only while there is text. Material 3's
 * `OutlinedTextField` cannot be this tall (its container is 56 dp and its icon slots 48 dp), so
 * the box is drawn around a `BasicTextField`. [label] names the field for accessibility services.
 */
@Composable
fun SoftSearchField(
    text: String,
    onTextChange: (String) -> Unit,
    label: String,
    placeholder: String = "Search",
    clearLabel: String = "Clear search",
    enabled: Boolean = true,
) {
    val c = AppTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val shape = RoundedCornerShape(SearchTokens.RADIUS.dp)
    val line = if (focused) FOCUSED_BORDER_DP.dp to c.primary else 1.dp to c.fieldBorder
    Row(
        Modifier
            .fillMaxWidth()
            .height(SearchTokens.HEIGHT.dp)
            .alpha(if (enabled) 1f else SearchTokens.DISABLED_OPACITY)
            .clip(shape)
            .background(c.surface)
            .border(line.first, line.second, shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Spacer(Modifier.width(SEARCH_START_DP.dp))
        LucideIcon(Lucide.SEARCH, SearchTokens.ICON.dp, c.onSurfaceFaint)
        Spacer(Modifier.width(SEARCH_GAP_DP.dp))
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
            if (text.isEmpty()) {
                Text(
                    placeholder,
                    style = MaterialTheme.typography.bodyLarge,
                    color = c.onSurfaceFaint,
                    maxLines = 1,
                )
            }
            BasicTextField(
                value = text,
                onValueChange = onTextChange,
                modifier = Modifier.fillMaxWidth().semantics { contentDescription = label },
                enabled = enabled,
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyLarge.copy(color = c.onSurface),
                cursorBrush = SolidColor(c.primary),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    imeAction = ImeAction.Search,
                ),
                interactionSource = interaction,
            )
        }
        if (SearchLook.showsClear(text)) {
            // The button takes no focus, so a focused field keeps it and its keyboard.
            Box(
                Modifier
                    .size(SearchTokens.HEIGHT.dp)
                    .clickable(enabled = enabled, role = Role.Button) { onTextChange("") }
                    .semantics { contentDescription = clearLabel },
                contentAlignment = Alignment.Center,
            ) {
                LucideIcon(Lucide.X, SearchTokens.ICON.dp, c.onSurfaceFaint)
            }
        }
    }
}

/** The search field's card: one that is empty, one that holds text and one that is disabled. */
@Composable
fun SearchFieldCard() {
    var empty by remember { mutableStateOf("") }
    var filled by remember { mutableStateOf("Row 4") }
    var disabled by remember { mutableStateOf("") }
    val muted = AppTheme.colors.onSurfaceMuted
    val caption = MaterialTheme.typography.bodySmall
    AppCard {
        CardHeader("Search field", "empty, with text, disabled")
        Text("Empty", style = caption, color = muted)
        SoftSearchField(
            empty, { empty = it }, label = "Search rows", placeholder = "Search 10,000 rows",
        )
        Text("With text, the clear button shows", style = caption, color = muted)
        SoftSearchField(filled, { filled = it }, label = "Search again")
        Text("Disabled", style = caption, color = muted)
        SoftSearchField(
            disabled, { disabled = it }, label = "Search off", placeholder = "Search is off",
            enabled = false,
        )
    }
}
