package dev.framebind.composetwin

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxColors
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonColors
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderColors
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp

// The checkbox, radio and slider cards (control_states/{checkbox,radio,slider}/mod.rs) on Material
// 3's own controls: Material's sizes, shapes and motion, in Soft's colours. The README's parity
// table lists what looks different.

private fun Color.faded(): Color = copy(alpha = ChoiceTokens.DISABLED_OPACITY)

/** The checkbox card: the five states, the box alone, a divider and the select-all group. */
@Composable
fun CheckboxCard() {
    AppCard {
        CardHeader("Checkbox", "tap it, or Tab and Space")
        for ((label, state, enabled) in ControlsFixtures.CHECKBOX_STATES) {
            CheckboxState(label, state, enabled)
        }
        BoxOnly()
        HorizontalDivider(color = AppTheme.colors.separator)
        RemindersGroup()
    }
}

/** One checkbox named [label] that starts at [first] and keeps its own state. */
@Composable
private fun CheckboxState(label: String, first: CheckState, enabled: Boolean) {
    var state by remember { mutableStateOf(first) }
    if (first == CheckState.MIXED) {
        TriStateRow(label, state, onClick = { state = state.tapped() })
    } else {
        CheckboxRow(label, state == CheckState.ON, { state = CheckState.of(it) }, enabled)
    }
}

/** The box with no text of its own: "Box only" is its name for accessibility services. */
@Composable
private fun BoxOnly() {
    var checked by remember { mutableStateOf(false) }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        Checkbox(
            checked = checked,
            onCheckedChange = { checked = it },
            modifier = Modifier.semantics { contentDescription = "Box only" },
            colors = checkboxColors(),
        )
        Caption("The box alone, named for services")
    }
}

/** "All reminders" over its three items, by the rule of [Reminders]. */
@Composable
private fun RemindersGroup() {
    var reminders by remember { mutableStateOf(Reminders()) }
    Column {
        TriStateRow("All reminders", reminders.all(), onClick = { reminders = reminders.tapAll() })
        Column(Modifier.padding(horizontal = Tokens.space.l.dp)) {
            ControlsFixtures.REMINDERS.forEachIndexed { index, label ->
                CheckboxRow(label, reminders.items[index], { reminders = reminders.set(index, it) })
            }
        }
    }
}

/** A checkbox and its label as one target: the row toggles, the box only draws. */
@Composable
private fun CheckboxRow(
    label: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    enabled: Boolean = true,
) {
    val input = Modifier.toggleable(
        value = checked,
        enabled = enabled,
        role = Role.Checkbox,
        onValueChange = onCheckedChange,
    )
    ChoiceRow(label, enabled, input) {
        Checkbox(checked, onCheckedChange = null, enabled = enabled, colors = checkboxColors())
    }
}

/** [CheckboxRow] for a box that can be partly checked. */
@Composable
private fun TriStateRow(label: String, state: CheckState, onClick: () -> Unit) {
    val shown = when (state) {
        CheckState.OFF -> ToggleableState.Off
        CheckState.ON -> ToggleableState.On
        CheckState.MIXED -> ToggleableState.Indeterminate
    }
    val input = Modifier.triStateToggleable(shown, role = Role.Checkbox, onClick = onClick)
    ChoiceRow(label, enabled = true, input = input) {
        TriStateCheckbox(shown, onClick = null, colors = checkboxColors())
    }
}

/** The radio card: four groups of three radios, a divider between them. */
@Composable
fun RadioCard() {
    AppCard {
        CardHeader("Radio", "tap it, or Tab and the arrows")
        ControlsFixtures.RADIO_GROUPS.forEachIndexed { index, group ->
            if (index > 0) HorizontalDivider(color = AppTheme.colors.separator)
            RadioGroup(group)
        }
    }
}

/** One group that keeps its own choice, under its caption. */
@Composable
private fun RadioGroup(group: ControlsFixtures.RadioCase) {
    var choice by remember { mutableStateOf(group.first) }
    Column {
        Caption(group.note)
        Column(Modifier.selectableGroup().semantics { contentDescription = group.name }) {
            group.labels.forEachIndexed { index, label ->
                val enabled = group.enabled && index != group.disabled
                val input = Modifier.selectable(
                    selected = choice == index,
                    enabled = enabled,
                    role = Role.RadioButton,
                    onClick = { choice = index },
                )
                ChoiceRow(label, enabled, input) {
                    RadioButton(
                        selected = choice == index,
                        onClick = null,
                        enabled = enabled,
                        colors = radioColors(),
                    )
                }
            }
        }
    }
}

/** [control] and its [label] in Body, 8 dp apart, on a line of at least 48 dp that takes [input]. */
@Composable
private fun ChoiceRow(
    label: String,
    enabled: Boolean,
    input: Modifier,
    control: @Composable RowScope.() -> Unit,
) {
    val color = AppTheme.colors.onSurface
    Row(
        Modifier.fillMaxWidth().then(input).heightIn(min = Tokens.MIN_TOUCH_DP.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.space.s.dp),
    ) {
        control()
        Text(
            label,
            Modifier.weight(1f),
            style = MaterialTheme.typography.bodyLarge,
            color = if (enabled) color else color.faded(),
        )
    }
}

/** The slider card: continuous with its value under it, stepped from 0 to 10 by 1, disabled. */
@Composable
fun SliderCard() {
    var volume by remember { mutableFloatStateOf(ControlsFixtures.VOLUME) }
    var rating by remember { mutableFloatStateOf(ControlsFixtures.RATING) }
    AppCard {
        CardHeader("Slider", "drag it, or Tab and the arrows")
        Column {
            Caption("Continuous")
            Slider(
                value = volume,
                onValueChange = { volume = it },
                modifier = Modifier.semantics { contentDescription = "Volume" },
                colors = sliderColors(),
            )
            Caption(SliderLook.valueText(volume))
        }
        HorizontalDivider(color = AppTheme.colors.separator)
        Column {
            Caption("Stepped, 0 to 10 by 1")
            Slider(
                value = rating,
                onValueChange = { rating = it },
                modifier = Modifier.semantics { contentDescription = "Rating" },
                valueRange = 0f..ControlsFixtures.RATING_MAX,
                steps = SliderLook.stepsBetween(
                    0f, ControlsFixtures.RATING_MAX, ControlsFixtures.RATING_STEP,
                ),
                colors = sliderColors(),
            )
        }
        HorizontalDivider(color = AppTheme.colors.separator)
        Column {
            Caption("Disabled")
            Slider(
                value = ControlsFixtures.BRIGHTNESS,
                onValueChange = {},
                modifier = Modifier.semantics { contentDescription = "Brightness" },
                enabled = false,
                colors = sliderColors(),
            )
        }
    }
}

/** A muted Caption line. */
@Composable
private fun Caption(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = AppTheme.colors.onSurfaceMuted,
    )
}

/** The box in `ControlAccent` with a white mark, its empty border in `FieldBorder`. */
@Composable
private fun checkboxColors(): CheckboxColors {
    val c = AppTheme.colors
    return CheckboxDefaults.colors(
        checkedColor = c.controlAccent,
        uncheckedColor = c.fieldBorder,
        checkmarkColor = c.switchKnob,
        disabledCheckedColor = c.controlAccent.faded(),
        disabledUncheckedColor = c.fieldBorder.faded(),
        disabledIndeterminateColor = c.controlAccent.faded(),
    )
}

/** The ring in `FieldBorder`, and in `ControlAccent` with its dot while chosen. */
@Composable
private fun radioColors(): RadioButtonColors {
    val c = AppTheme.colors
    return RadioButtonDefaults.colors(
        selectedColor = c.controlAccent,
        unselectedColor = c.fieldBorder,
        disabledSelectedColor = c.controlAccent.faded(),
        disabledUnselectedColor = c.fieldBorder.faded(),
    )
}

/**
 * The thumb and the track up to it in `ControlAccent`, the rest in `FillPressed`; each tick in the
 * colour of the other part, as Material's defaults pair them.
 */
@Composable
private fun sliderColors(): SliderColors {
    val c = AppTheme.colors
    return SliderDefaults.colors(
        thumbColor = c.controlAccent,
        activeTrackColor = c.controlAccent,
        activeTickColor = c.fillPressed,
        inactiveTrackColor = c.fillPressed,
        inactiveTickColor = c.controlAccent,
        disabledThumbColor = c.controlAccent.faded(),
        disabledActiveTrackColor = c.controlAccent.faded(),
        disabledActiveTickColor = c.fillPressed.faded(),
        disabledInactiveTrackColor = c.fillPressed.faded(),
        disabledInactiveTickColor = c.controlAccent.faded(),
    )
}
