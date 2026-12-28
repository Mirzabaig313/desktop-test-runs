import 'package:material_ui/material_ui.dart';

import 'theme.dart';

enum ButtonVariant { filled, tonal, text }

final _buttonShape = RoundedRectangleBorder(borderRadius: BorderRadius.circular(Space.radiusM));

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
