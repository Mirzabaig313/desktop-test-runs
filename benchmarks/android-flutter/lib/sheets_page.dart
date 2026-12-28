import 'package:material_ui/material_ui.dart';

import 'feed_page.dart';
import 'footer.dart';
import 'theme.dart';
import 'ui.dart';

const _sheetHeightFactor = 0.6;

const _dialogMaxWidth = 560.0;

class SheetsPage extends StatelessWidget {
  const SheetsPage({super.key});

  @override
  Widget build(BuildContext context) {
    return Stack(
      fit: StackFit.expand,
      children: [
        const SafeArea(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(child: FeedPage()),
              PageFooter(),
            ],
          ),
        ),
        Align(
          alignment: Alignment.bottomCenter,
          child: FractionallySizedBox(
            widthFactor: 1,
            heightFactor: _sheetHeightFactor,
            child: _Sheet(onDone: () => _showFixtureDialog(context)),
          ),
        ),
      ],
    );
  }
}

Future<void> _showFixtureDialog(BuildContext context) => showDialog<void>(
  context: context,
  barrierColor: AppColors.of(context).scrim,
  builder: (_) => const _FixtureDialog(),
);

class _Sheet extends StatelessWidget {
  const _Sheet({required this.onDone});

  final VoidCallback onDone;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return Material(
      color: AppColors.of(context).surface,
      child: Padding(
        padding: const EdgeInsets.all(Space.l),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisAlignment: MainAxisAlignment.start,
          spacing: Space.s,
          children: [
            Text('Sheet', style: type.titleMedium),
            Text('An opaque sheet over the lower part of the page.', style: type.bodyLarge),
            AppButton('Done', ButtonVariant.filled, onDone),
          ],
        ),
      ),
    );
  }
}

class _FixtureDialog extends StatelessWidget {
  const _FixtureDialog();

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return Dialog(
      backgroundColor: AppColors.of(context).surface,
      surfaceTintColor: Colors.transparent,
      elevation: 2,
      insetPadding: const EdgeInsets.all(Space.l),
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(Space.radiusL)),
      constraints: const BoxConstraints(maxWidth: _dialogMaxWidth),
      child: Padding(
        padding: const EdgeInsets.all(Space.xl),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: Space.l,
          children: [
            Semantics(container: true, child: Text('Fixture dialog', style: type.titleMedium)),
            Semantics(
              container: true,
              child: Text('A dialog over the sheet and the cards.', style: type.bodyLarge),
            ),
            Row(
              mainAxisAlignment: MainAxisAlignment.end,
              children: [AppButton('Close', ButtonVariant.text, () => Navigator.of(context).pop())],
            ),
          ],
        ),
      ),
    );
  }
}
