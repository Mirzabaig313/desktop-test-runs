import 'package:material_ui/material_ui.dart';

import 'controls_cards.dart';
import 'controls_fixtures.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';
import 'ui.dart';

/// The Controls page (`--es open controls`): the cards of the gallery's Controls section
/// (crates/framebind-gallery/src/control_states/) in a scrolling column, 16 dp padding and 12 dp
/// between cards, in the order of the gallery's section. The segmented control is Home's Theme
/// card, not repeated here. The theme follows the system setting.
class ControlsPage extends StatelessWidget {
  const ControlsPage({super.key});

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(Space.l),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: Space.m,
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text('Controls', style: type.titleLarge),
              const MutedCaption("The redesign's controls in Soft"),
            ],
          ),
          const _TokensCard(),
          const TopBarCard(),
          const SwitchCard(),
          const ChipCard(),
          const AvatarCard(),
          const GroupedListCard(),
          const SearchFieldCard(),
          const TabBarCard(),
        ],
      ),
    );
  }
}

/// The new tokens on one card: Display and Number text, the five tiles, the labelled colours.
class _TokensCard extends StatelessWidget {
  const _TokensCard();

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final type = Theme.of(context).textTheme;
    return AppCard(
      children: [
        const CardHeader(ControlsFixtures.tokensTitle, ControlsFixtures.tokensStatus),
        Text(ControlsFixtures.displayText, style: AppType.display.style),
        Row(
          spacing: Space.s,
          children: [
            Text(ControlsFixtures.numberFigure, style: AppType.number.style),
            const Flexible(child: MutedCaption(ControlsFixtures.numberText)),
          ],
        ),
        Row(
          spacing: Space.s,
          children: [
            _Tile(Lucide.house, c.tileBlue, 'Blue tile'),
            _Tile(Lucide.layoutGrid, c.tileOrange, 'Orange tile'),
            _Tile(Lucide.textCursorInput, c.tilePurple, 'Purple tile'),
            _Tile(Lucide.flaskConical, c.tileIndigo, 'Indigo tile'),
            _Tile(Lucide.list, c.tileGreen, 'Green tile'),
          ],
        ),
        Wrap(
          spacing: Space.s,
          runSpacing: Space.s,
          children: [
            _Swatch('Selected', c.accentTint, c.onSurface),
            _Swatch('Strong tint', c.accentTintStrong, c.onSurface),
            _Swatch('Pressed', c.fillPressed, c.onSurface),
            _Swatch('Chip on', c.chipOn, c.onChipOn),
            _Swatch('Switch on', c.switchOn, c.switchKnob),
            _Swatch('Switch off', c.switchOff, c.switchKnob),
          ],
        ),
        Row(
          spacing: Space.s,
          children: [
            LucideIcon(Lucide.settings, size: 18, color: c.icon),
            Flexible(
              child: Text(
                ControlsFixtures.iconText,
                style: type.bodyLarge?.copyWith(color: c.onSurfaceFaint),
              ),
            ),
          ],
        ),
      ],
    );
  }
}

/// An icon tile: an 18 dp icon in the symbol colour on [fill], 6 dp around it, 8 dp corners. The
/// tile is named by [label].
class _Tile extends StatelessWidget {
  const _Tile(this.icon, this.fill, this.label);

  final IconPaths icon;
  final Color fill;
  final String label;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.all(6),
    decoration: BoxDecoration(color: fill, borderRadius: BorderRadius.circular(Space.radiusS)),
    child: LucideIcon(
      icon,
      size: 18,
      color: AppColors.of(context).onTile,
      semanticLabel: label,
    ),
  );
}

/// A capsule of [fill] with [label] in [on], Caption type.
class _Swatch extends StatelessWidget {
  const _Swatch(this.label, this.fill, this.on);

  final String label;
  final Color fill;
  final Color on;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.symmetric(horizontal: Space.m, vertical: Space.xs),
    decoration: BoxDecoration(color: fill, borderRadius: BorderRadius.circular(Space.radiusFull)),
    child: Text(label, style: Theme.of(context).textTheme.bodySmall?.copyWith(color: on)),
  );
}
