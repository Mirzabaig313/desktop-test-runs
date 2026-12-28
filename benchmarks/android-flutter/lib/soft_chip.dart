import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';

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
