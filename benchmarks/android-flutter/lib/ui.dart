import 'package:material_ui/material_ui.dart';

import 'theme.dart';

/// The gallery's `ButtonVariant`.
enum ButtonVariant { filled, tonal, text }

/// The look's button shape: `ButtonShape::Rounded(12.0)`, the medium radius.
final _buttonShape = RoundedRectangleBorder(borderRadius: BorderRadius.circular(Space.radiusM));

/// A Material 3 button with the gallery's look: Label type, 12 dp corners, 16 dp side padding,
/// 48 dp minimum height, the variant's colours. Material keeps its own minimum width (64 dp) and
/// its ink ripple (README, parity table).
class AppButton extends StatelessWidget {
  const AppButton(this.label, this.variant, this.onPressed, {super.key});

  final String label;
  final ButtonVariant variant;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    const padding = EdgeInsets.symmetric(horizontal: Space.l);
    const minimum = Size(64, Space.minTouch);
    final child = Text(label, maxLines: 1);
    switch (variant) {
      case ButtonVariant.filled:
        return FilledButton(
          onPressed: onPressed,
          style: FilledButton.styleFrom(
            backgroundColor: c.primaryFill,
            foregroundColor: c.onPrimary,
            padding: padding,
            minimumSize: minimum,
            shape: _buttonShape,
          ),
          child: child,
        );
      case ButtonVariant.tonal:
        // White in light and the quiet fill in dark, with the look's 1 dp `Outline` hairline.
        return FilledButton.tonal(
          onPressed: onPressed,
          style: FilledButton.styleFrom(
            backgroundColor: c.tonalFill,
            foregroundColor: c.primary,
            padding: padding,
            minimumSize: minimum,
            shape: _buttonShape,
            side: BorderSide(color: c.outline),
          ),
          child: child,
        );
      case ButtonVariant.text:
        return TextButton(
          onPressed: onPressed,
          style: TextButton.styleFrom(
            foregroundColor: c.primary,
            padding: padding,
            minimumSize: minimum,
            shape: _buttonShape,
          ),
          child: child,
        );
    }
  }
}

/// A card: Surface colour, 16 dp corners, a 1 dp `Separator` line and no shadow, 16 dp padding.
/// Material's `Card` merges its texts into one accessibility node; [separateNodes] turns that
/// off, so each text is its own node, as in the gallery. A card with no [padding] lets its
/// children reach its edges.
class AppCard extends StatelessWidget {
  const AppCard({
    required this.children,
    this.gap = Space.s,
    this.padding = Space.l,
    this.separateNodes = false,
    super.key,
  });

  final List<Widget> children;
  final double gap;
  final double padding;
  final bool separateNodes;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    return Card(
      margin: EdgeInsets.zero,
      semanticContainer: !separateNodes,
      color: c.surface,
      surfaceTintColor: Colors.transparent,
      elevation: 0,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(Space.radiusL),
        side: BorderSide(color: c.separator),
      ),
      child: Padding(
        padding: EdgeInsets.all(padding),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: gap,
          children: children,
        ),
      ),
    );
  }
}

/// A card's title (Headline) with a short muted Caption status on the right, one line.
class CardHeader extends StatelessWidget {
  const CardHeader(this.title, this.status, {super.key});

  final String title;
  final String status;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return Row(
      spacing: Space.s,
      children: [
        Text(title, style: type.titleMedium),
        Expanded(
          child: Text(
            status,
            style: type.bodySmall?.copyWith(color: AppColors.of(context).onSurfaceMuted),
            textAlign: TextAlign.end,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
        ),
      ],
    );
  }
}

/// A Caption line in the muted colour: a card's caption and a section's note.
class MutedCaption extends StatelessWidget {
  const MutedCaption(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Text(
    text,
    style: Theme.of(context).textTheme.bodySmall?.copyWith(
      color: AppColors.of(context).onSurfaceMuted,
    ),
  );
}
