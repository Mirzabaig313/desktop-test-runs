package dev.framebind.composetwin

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp

/**
 * Soft's switch: a 44 x 26 track with a 22 dp knob that widens 4 dp while pressed and slides on a
 * spring of stiffness 900 and damping ratio 0.85. Material 3's `Switch` is 52 x 32 with a 24 dp
 * knob and takes no size, so this one is drawn: a track, a knob, `toggleable` with the switch
 * role and a 48 dp touch target. With [onCheckedChange] null it only draws (the row around it
 * takes the touch). [label] names it for accessibility services.
 */
@Composable
fun SoftSwitch(
    checked: Boolean,
    onCheckedChange: ((Boolean) -> Unit)?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    label: String? = null,
) {
    val c = AppTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    // The knob's place is read in the layout phase, so a frame of the slide recomposes nothing.
    val at = animateFloatAsState(
        targetValue = if (checked) 1f else 0f,
        animationSpec = spring(SwitchTokens.SLIDE_DAMPING_RATIO, SwitchTokens.SLIDE_STIFFNESS),
        label = "switch",
    )
    val knob = SwitchGeometry.knob(at.value, pressed)
    var semanticsModifier: Modifier = Modifier
    if (label != null) semanticsModifier = Modifier.semantics { contentDescription = label }
    val touch = if (onCheckedChange == null) {
        Modifier
    } else {
        Modifier.minimumInteractiveComponentSize().toggleable(
            value = checked,
            enabled = enabled,
            role = Role.Switch,
            interactionSource = interaction,
            indication = null,
            onValueChange = onCheckedChange,
        )
    }
    Box(
        modifier
            .then(touch)
            .then(semanticsModifier)
            .alpha(if (enabled) 1f else SwitchTokens.DISABLED_OPACITY)
            .size(SwitchTokens.TRACK_WIDTH.dp, SwitchTokens.TRACK_HEIGHT.dp)
            .background(if (checked) c.switchOn else c.switchOff, CircleShape),
    ) {
        Box(
            Modifier
                .offset {
                    val place = SwitchGeometry.knob(at.value, pressed)
                    IntOffset(place.left.dp.roundToPx(), SwitchTokens.KNOB_INSET.dp.roundToPx())
                }
                .size(knob.width.dp, (SwitchTokens.TRACK_HEIGHT - 2 * SwitchTokens.KNOB_INSET).dp)
                .shadow(
                    elevation = SwitchTokens.KNOB_SHADOW_DY.dp,
                    shape = CircleShape,
                    ambientColor = KnobShadow,
                    spotColor = KnobShadow,
                )
                .background(c.switchKnob, CircleShape),
        )
    }
}

/** The knob's shadow colour: zinc 950 at alpha 51 (the platform's shadow is not Soft's Gaussian). */
private val KnobShadow = Color(9, 9, 11, SwitchTokens.KNOB_SHADOW_ALPHA)

/**
 * Soft's switch row: the title in Body at weight 500, an optional Caption subtitle in the muted
 * colour, the switch at the end, 16 dp at the sides and 12 dp between the parts, at least 56 dp
 * tall (68 with a subtitle). The whole row takes the touch.
 */
@Composable
fun SoftSwitchRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    subtitle: String? = null,
) {
    val c = AppTheme.colors
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = ListGeometry.rowHeight(subtitle != null).dp)
            .toggleable(checked, role = Role.Switch, onValueChange = onCheckedChange)
            .padding(horizontal = ListTokens.ROW_PADDING.dp, vertical = Tokens.space.xs.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(ListTokens.LEADING_GAP.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight(SwitchTokens.TITLE_WEIGHT),
            )
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceMuted)
            }
        }
        SoftSwitch(checked, onCheckedChange = null)
    }
}

/** The switch card: four switches in their states, a divider and two switch rows. */
@Composable
fun SwitchCard() {
    var reduce by remember { mutableStateOf(false) }
    var wifi by remember { mutableStateOf(true) }
    EdgeCard(
        gap = Tokens.space.s,
        lines = {
            CardHeader("Switch", "tap it, or Tab and Space")
            for ((label, on, enabled) in ControlsFixtures.SWITCH_STATES) {
                SwitchState(label, on, enabled)
            }
        },
        rows = {
            SoftSwitchRow(
                "Reduce motion", reduce, { reduce = it }, subtitle = "Shorter, simpler transitions",
            )
            SoftSwitchRow("Wi-Fi", wifi, { wifi = it })
            Text(
                "A press widens the knob; Tab shows the focus ring.",
                Modifier.padding(Tokens.space.l.dp),
                style = MaterialTheme.typography.bodySmall,
                color = AppTheme.colors.onSurfaceMuted,
            )
        },
    )
}

/** One switch that starts [on], with [label] beside it; it keeps its own state. */
@Composable
private fun SwitchState(label: String, on: Boolean, enabled: Boolean) {
    var state by remember { mutableStateOf(on) }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        Text(
            label,
            Modifier.weight(1f),
            style = MaterialTheme.typography.bodySmall,
            color = AppTheme.colors.onSurfaceMuted,
        )
        SoftSwitch(state, { state = it }, enabled = enabled, label = "$label switch")
    }
}
