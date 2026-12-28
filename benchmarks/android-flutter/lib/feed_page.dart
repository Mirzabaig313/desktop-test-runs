import 'package:material_ui/material_ui.dart';

import 'theme.dart';
import 'ui.dart';

const feedCardCount = 12;

const _firstLine = 'A first line of fixed fixture text, long enough to wrap once.';
const _secondLine = 'A second line, shorter.';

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
