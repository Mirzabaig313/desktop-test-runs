import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'soft_switch.dart';
import 'theme.dart';

enum Leading { none, tile, avatar }

class IconTile extends StatelessWidget {
  const IconTile(this.icon, this.fill, {super.key});

  final IconPaths icon;
  final Color fill;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    return Container(
      width: ListTokens.tileSize,
      height: ListTokens.tileSize,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: fill,
        borderRadius: BorderRadius.circular(ListTokens.tileRadius),
        border: Border.all(color: c.separator, width: ListTokens.tileLine),
      ),
      child: LucideIcon(icon, size: ListTokens.tileIcon, color: c.onTile),
    );
  }
}

double separatorStart(Leading leading) {
  final slot = switch (leading) {
    Leading.none => null,
    Leading.tile => ListTokens.tileSize,
    Leading.avatar => ListTokens.avatarSize,
  };
  if (slot == null) return ListTokens.separatorInset;
  return ListTokens.rowPadding + slot + ListTokens.leadingGap;
}

class RowSpec {
  const RowSpec(
    this.title, {
    this.subtitle,
    this.value,
    this.chevron = false,
    this.leading = Leading.none,
    this.leadingWidget,
    this.selected,
    this.endCheck = true,
    this.enabled = true,
    this.switched,
    this.onTap,
    this.onLongPress,
    this.semanticLabel,
    this.truncate = false,
  });

  final String title;
  final String? subtitle;
  final String? value;
  final bool chevron;
  final Leading leading;
  final Widget? leadingWidget;
  final bool? selected;
  final bool endCheck;
  final bool enabled;
  final bool? switched;
  final VoidCallback? onTap;
  final VoidCallback? onLongPress;
  final String? semanticLabel;
  final bool truncate;
}

class SoftRow extends StatelessWidget {
  const SoftRow(this.row, {super.key});

  final RowSpec row;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final type = Theme.of(context).textTheme;
    final selected = row.selected == true;
    final faint = !row.enabled;
    final tile = ListTile(
      enabled: row.enabled,
      tileColor: selected ? c.accentTint : null,
      contentPadding: const EdgeInsets.symmetric(horizontal: ListTokens.rowPadding),
      horizontalTitleGap: ListTokens.leadingGap,
      minLeadingWidth: 0,
      minVerticalPadding: Space.xs,
      minTileHeight: row.subtitle != null ? ListTokens.twoLineHeight : ListTokens.oneLineHeight,
      leading: row.leadingWidget == null
          ? null
          : Opacity(
              opacity: faint ? ListTokens.disabledLeadingOpacity : 1,
              child: row.leadingWidget,
            ),
      title: Text(
        row.title,
        maxLines: row.truncate ? 1 : null,
        overflow: row.truncate ? TextOverflow.ellipsis : null,
        style: type.bodyLarge?.copyWith(
          fontWeight: FontWeight.values[ListTokens.titleWeight ~/ 100 - 1],
          color: faint ? c.onSurfaceFaint : c.onSurface,
        ),
      ),
      subtitle: row.subtitle == null
          ? null
          : Text(
              row.subtitle!,
              maxLines: row.truncate ? 1 : null,
              overflow: row.truncate ? TextOverflow.ellipsis : null,
              style: type.bodySmall?.copyWith(color: faint ? c.onSurfaceFaint : c.onSurfaceMuted),
            ),
      trailing: _trailing(c, type, selected, faint),
      onTap: row.onTap,
      onLongPress: row.onLongPress,
    );
    if (row.semanticLabel != null) {
      return Semantics(
        label: row.semanticLabel,
        button: row.onTap != null,
        selected: row.selected,
        excludeSemantics: true,
        onTap: row.onTap,
        onLongPress: row.onLongPress,
        child: tile,
      );
    }
    return row.selected == null ? tile : Semantics(selected: selected, child: tile);
  }

  Widget? _trailing(AppColors c, TextTheme type, bool selected, bool faint) {
    final showCheck = row.selected != null && row.endCheck;
    if (row.value == null && !row.chevron && !showCheck && row.switched == null) return null;
    return Row(
      mainAxisSize: MainAxisSize.min,
      spacing: ListTokens.leadingGap,
      children: [
        if (row.value != null)
          Text(
            row.value!,
            maxLines: 1,
            style: type.bodySmall?.copyWith(color: faint ? c.onSurfaceFaint : c.onSurfaceMuted),
          ),
        if (row.chevron)
          LucideIcon(Lucide.chevronRight, size: ListTokens.trailingIcon, color: c.onSurfaceFaint),
        if (showCheck)
          LucideIcon(
            Lucide.check,
            size: ListTokens.trailingIcon,
            color: selected ? c.primary : Colors.transparent,
          ),
        if (row.switched != null)
          SoftSwitch(value: row.switched!, onChanged: null, enabled: row.enabled),
      ],
    );
  }
}

class ListSection extends StatelessWidget {
  const ListSection(this.label, this.rows, {this.count, super.key});

  final String label;
  final List<RowSpec> rows;
  final String? count;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final type = Theme.of(context).textTheme;
    final muted = type.bodySmall?.copyWith(color: c.onSurfaceMuted);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(
            ListTokens.headerInset,
            ListTokens.sectionGap,
            ListTokens.headerInset,
            ListTokens.headerGap,
          ),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  label,
                  style: muted?.copyWith(
                    fontWeight: FontWeight.values[ListTokens.titleWeight ~/ 100 - 1],
                  ),
                ),
              ),
              if (count != null) Text(count!, style: muted),
            ],
          ),
        ),
        Semantics(
          container: true,
          label: label,
          child: Material(
            color: c.surface,
            clipBehavior: Clip.antiAlias,
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(Space.radiusL),
              side: BorderSide(color: c.separator),
            ),
            child: Column(
              children: [
                for (var i = 0; i < rows.length; i++) ...[
                  if (i > 0)
                    Divider(
                      height: 1,
                      thickness: 1,
                      indent: separatorStart(rows[i].leading),
                      color: c.separator,
                    ),
                  SoftRow(rows[i]),
                ],
              ],
            ),
          ),
        ),
      ],
    );
  }
}
