import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';

/// The gallery's large title on Material 3's `SliverAppBar.large`, which here never collapses.
class LargeBar extends StatelessWidget {
  const LargeBar(this.title, {this.subtitle, this.actions = const [], this.onAction, super.key});

  final String title;
  final String? subtitle;

  final List<(IconPaths, String)> actions;

  final VoidCallback? onAction;

  static const double height = 152;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    return SizedBox(
      height: height,
      child: CustomScrollView(
        physics: const NeverScrollableScrollPhysics(),
        slivers: [
          SliverAppBar.large(
            primary: false,
            automaticallyImplyLeading: false,
            backgroundColor: Colors.transparent,
            surfaceTintColor: Colors.transparent,
            scrolledUnderElevation: 0,
            foregroundColor: c.onSurface,
            title: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Semantics(header: true, child: Text(title)),
                if (subtitle != null)
                  Text(
                    subtitle!,
                    style: Theme.of(context).textTheme.bodySmall?.copyWith(color: c.onSurfaceMuted),
                  ),
              ],
            ),
            actions: [
              for (final (icon, label) in actions)
                IconButton(
                  tooltip: label,
                  onPressed: onAction ?? () {},
                  icon: LucideIcon(icon, size: TopBarTokens.icon, color: c.primary),
                ),
            ],
          ),
        ],
      ),
    );
  }
}

class StandardBar extends StatelessWidget {
  const StandardBar(this.title, {this.subtitle, this.actions = const [], this.onAction, super.key});

  final String title;
  final String? subtitle;

  final List<(IconPaths, String)> actions;

  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final textTheme = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: Space.l, vertical: Space.s),
      child: Row(
        spacing: Space.m,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(title, style: textTheme.titleMedium),
                if (subtitle != null)
                  Text(subtitle!, style: textTheme.bodySmall?.copyWith(color: c.onSurfaceMuted)),
              ],
            ),
          ),
          for (final (icon, label) in actions)
            IconButton(
              tooltip: label,
              onPressed: onAction ?? () {},
              icon: LucideIcon(icon, size: TopBarTokens.icon, color: c.primary),
            ),
        ],
      ),
    );
  }
}
