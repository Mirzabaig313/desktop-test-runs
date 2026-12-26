import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';

/// Soft's attached tab bar on Material 3's `NavigationBar`: `Surface`, a 1 dp `Separator` line
/// on top (drawn over the bar's first dp, as the gallery's line takes the top of its 80 dp),
/// icons of 22 dp, labels of 12 sp at weight 500. The chosen tab's icon is `Primary` and its
/// label `OnSurface`; the others are `OnSurfaceMuted`. Material's own indicator is 64 x 32 dp and
/// has no size parameter, so it is left transparent and the 56 x 30 dp `AccentTint` pill is drawn
/// around the icon. The bar takes no safe area: the page pads the system bars already.
class SoftTabBar extends StatelessWidget {
  const SoftTabBar({
    required this.tabs,
    required this.selected,
    required this.onOpen,
    super.key,
  });

  final List<(String, IconPaths)> tabs;
  final int selected;
  final ValueChanged<int> onOpen;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    Widget pill(IconPaths icon, bool chosen) => Container(
      width: TabBarTokens.pillWidth,
      height: TabBarTokens.pillHeight,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: chosen ? c.accentTint : Colors.transparent,
        borderRadius: BorderRadius.circular(Space.radiusFull),
      ),
      child: LucideIcon(
        icon,
        size: TabBarTokens.icon,
        color: chosen ? c.primary : c.onSurfaceMuted,
      ),
    );
    final label = Theme.of(context).textTheme.labelLarge?.copyWith(
      fontSize: TabBarTokens.labelSize,
      fontWeight: FontWeight.values[TabBarTokens.labelWeight ~/ 100 - 1],
    );
    return Semantics(
      container: true,
      label: 'Tabs',
      child: Stack(
        children: [
          NavigationBar(
            height: TabBarTokens.height,
            selectedIndex: selected,
            onDestinationSelected: onOpen,
            backgroundColor: c.surface,
            surfaceTintColor: Colors.transparent,
            shadowColor: Colors.transparent,
            elevation: 0,
            indicatorColor: Colors.transparent,
            labelTextStyle: WidgetStateProperty.resolveWith(
              (states) => label?.copyWith(
                color: states.contains(WidgetState.selected) ? c.onSurface : c.onSurfaceMuted,
              ),
            ),
            destinations: [
              for (final (name, icon) in tabs)
                NavigationDestination(
                  icon: pill(icon, false),
                  selectedIcon: pill(icon, true),
                  label: name,
                ),
            ],
          ),
          Positioned(
            left: 0,
            right: 0,
            top: 0,
            child: Container(height: TabBarTokens.line, color: c.separator),
          ),
        ],
      ),
    );
  }
}
