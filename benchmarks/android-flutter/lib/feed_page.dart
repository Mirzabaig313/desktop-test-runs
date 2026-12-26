import 'package:material_ui/material_ui.dart';

import 'theme.dart';
import 'ui.dart';

/// How many cards the feed holds, as the gallery's scene S2: enough to scroll past the screen.
const feedCardCount = 12;

const _firstLine = 'A first line of fixed fixture text, long enough to wrap once.';
const _secondLine = 'A second line, shorter.';

/// The card feed (crates/framebind-gallery/src/scene_set/feed.rs, scene S2): 12 cards in a
/// vertical scroll, 12 dp between them, 16 dp padding. Each card holds the title "Card n"
/// (Headline), a Body line, a muted Body line and a row with one Tonal button "Open" that does
/// nothing, or runs [onOpen] (the Transition page pushes a page). A `ListView`, as for any list
/// of cards: it builds the cards near the screen only.
class FeedPage extends StatelessWidget {
  const FeedPage({this.onOpen, super.key});

  final VoidCallback? onOpen;

  @override
  Widget build(BuildContext context) {
    return ListView.separated(
      padding: const EdgeInsets.all(Space.l),
      itemCount: feedCardCount,
      separatorBuilder: (_, _) => const SizedBox(height: Space.m),
      itemBuilder: (_, index) => _FeedCard(index + 1, onOpen),
    );
  }
}

class _FeedCard extends StatelessWidget {
  const _FeedCard(this.number, this.onOpen);

  final int number;
  final VoidCallback? onOpen;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return AppCard(
      separateNodes: true,
      children: [
        Text('Card $number', style: type.titleMedium),
        Text(_firstLine, style: type.bodyLarge),
        Text(
          _secondLine,
          style: type.bodyLarge?.copyWith(color: AppColors.of(context).onSurfaceMuted),
        ),
        Row(children: [AppButton('Open', ButtonVariant.tonal, onOpen ?? () {})]),
      ],
    );
  }
}
