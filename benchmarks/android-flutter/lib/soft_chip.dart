import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';

/// Soft's filter chip on Material 3's `FilterChip`: a capsule 32 dp tall with a 1 dp `Outline`
/// line, the label at 14 sp, `ChipOn` and its label while chosen. A chip with no [onTap] is
/// disabled and shows a faint label (a chosen one, the chip-on colours at 0.38). Material keeps
/// its ripple in place of `FillPressed` and its 48 dp touch height, as Soft does.
class SoftChip extends StatelessWidget {
  const SoftChip(this.label, {required this.selected, required this.onTap, this.icon, super.key});

  final String label;
  final bool selected;
  final VoidCallback? onTap;
  final IconPaths? icon;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final usable = onTap != null;
    final faded = ChipTokens.disabledOpacity;
    final labelColor = selected
        ? (usable ? c.onChipOn : c.onChipOn.withValues(alpha: faded))
        : (usable ? c.onSurface : c.onSurfaceFaint);
    final fill = selected ? (usable ? c.chipOn : c.chipOn.withValues(alpha: faded)) : c.surface;
    final line = selected ? fill : c.outline;
    return FilterChip(
      selected: selected,
      onSelected: usable ? (_) => onTap!() : null,
      showCheckmark: false,
      label: Text(label),
      labelStyle: Theme.of(context).textTheme.labelLarge?.copyWith(
        fontSize: ChipTokens.labelSize,
        color: labelColor,
      ),
      avatar: icon == null
          ? null
          : LucideIcon(icon!, size: ChipTokens.icon, color: labelColor),
      // The line is drawn outside the body, so it takes none of the 32 dp or the 12 dp sides.
      shape: StadiumBorder(side: BorderSide(color: line, strokeAlign: BorderSide.strokeAlignOutside)),
      color: WidgetStatePropertyAll(fill),
      padding: const EdgeInsets.symmetric(horizontal: ChipTokens.padding),
      labelPadding: EdgeInsetsDirectional.only(start: icon == null ? 0 : ChipTokens.iconGap),
      visualDensity: VisualDensity.standard,
      materialTapTargetSize: MaterialTapTargetSize.padded,
      elevation: 0,
      pressElevation: 0,
      surfaceTintColor: Colors.transparent,
    );
  }
}

/// A row of chips that scrolls sideways: 8 dp between chips and 4 dp at the sides (the room for
/// a focus ring), one group named [label].
class ChipRow extends StatelessWidget {
  const ChipRow({required this.label, required this.chips, super.key});

  final String label;
  final List<Widget> chips;

  @override
  Widget build(BuildContext context) {
    return Semantics(
      container: true,
      label: label,
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: Space.xs),
        child: Row(spacing: ChipTokens.gap, children: chips),
      ),
    );
  }
}
