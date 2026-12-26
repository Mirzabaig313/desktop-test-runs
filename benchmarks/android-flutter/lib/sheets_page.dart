import 'package:material_ui/material_ui.dart';

import 'feed_page.dart';
import 'footer.dart';
import 'theme.dart';
import 'ui.dart';

/// The share of the window's height the sheet covers, from the bottom.
const _sheetHeightFactor = 0.6;

/// The widest the dialog's card grows, in dp, as the gallery's dialog.
const _dialogMaxWidth = 560.0;

/// Stacked sheets (crates/framebind-gallery/src/scene_set/sheets.rs, scene S3): the Feed page
/// at its top, an opaque Surface sheet over the lower 60% of the whole window (the system bars
/// and the footer included, as the gallery's sheet is absolute in its root; square corners, no
/// handle, no shadow) and, once "Done" is tapped, a dialog with its scrim over both. The page
/// starts with the sheet shown and the dialog closed; "Close" closes the dialog and the sheet
/// stays. The app's frame leaves the window to this page (`pageOwnsFrame`): the page places the
/// safe area and the footer itself, under the sheet.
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

/// The sheet: a Surface box holding a column (padding 16 dp, 8 dp between children) whose
/// children fill its width, as the gallery's column does.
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

/// The gallery's dialog: a Surface card with 16 dp corners and the raised shadow, 24 dp
/// padding, 16 dp between its parts and at most 560 dp wide, centred inside the safe area with
/// 16 dp around it; the title in Headline, the body, and one plain button at the end.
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
            // `Dialog` merges its texts into one node; a container keeps each text its own.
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
