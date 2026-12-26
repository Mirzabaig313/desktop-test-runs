import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';

/// Soft's large title on Material 3's `SliverAppBar.large`, expanded and never collapsing (a
/// `CustomScrollView` that does not scroll holds it, since a sliver needs one): the title in
/// Display (28 sp at 600, Material's headlineMedium slot), an optional Caption [subtitle] under
/// it, and icon buttons in `Primary`. The bar takes no safe area (the page is already inside it)
/// and no container colour. Material's bar is 152 dp tall with its buttons in a row above the
/// title, where Soft's is one row of 64 dp with the buttons beside the title; Material insets
/// the title 16 dp, Soft 20 dp. A tap on a button runs [onAction].
class LargeBar extends StatelessWidget {
  const LargeBar(this.title, {this.subtitle, this.actions = const [], this.onAction, super.key});

  final String title;
  final String? subtitle;

  /// Icon buttons at the end: the icon and the name of the button.
  final List<(IconPaths, String)> actions;

  /// What a tap on any of the [actions] runs; nothing when null.
  final VoidCallback? onAction;

  /// Material's expanded large bar, in dp.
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

/// The standard bar of the Controls card: the Headline title, with an optional Caption
/// [subtitle] under it, then icon buttons in `Primary` that run [onAction], in a row padded 16 by
/// 8 dp with 12 dp between (the Back button needs a navigator).
class StandardBar extends StatelessWidget {
  const StandardBar(this.title, {this.subtitle, this.actions = const [], this.onAction, super.key});

  final String title;
  final String? subtitle;

  /// Icon buttons at the end: the icon and the name of the button.
  final List<(IconPaths, String)> actions;

  /// What a tap on any of the [actions] runs; nothing when null.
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
