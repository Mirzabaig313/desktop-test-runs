import 'package:material_ui/material_ui.dart';

import 'lucide.dart';
import 'svg_path.dart';

/// A Lucide icon: its paths stroked 2 units wide with round caps and joins on a 24 unit view
/// box, scaled to [size], as the gallery draws them. With a [semanticLabel] it is an image to
/// accessibility services; without one it is decoration, as the gallery's icons inside a named
/// control.
class LucideIcon extends StatelessWidget {
  const LucideIcon(this.icon, {required this.size, required this.color, this.semanticLabel, super.key});

  final IconPaths icon;
  final double size;
  final Color color;
  final String? semanticLabel;

  @override
  Widget build(BuildContext context) {
    final painted = SizedBox.square(
      dimension: size,
      child: CustomPaint(painter: _IconPainter(icon, color)),
    );
    if (semanticLabel == null) return ExcludeSemantics(child: painted);
    return Semantics(label: semanticLabel, image: true, excludeSemantics: true, child: painted);
  }
}

// The parsed paths of each icon, made once.
final Map<IconPaths, List<Path>> _parsed = {};

class _IconPainter extends CustomPainter {
  const _IconPainter(this.icon, this.color);

  final IconPaths icon;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final scale = size.width / Lucide.viewbox;
    final paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = Lucide.strokeWidth
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    canvas.save();
    // The stroke is in view box units, so the canvas scale sizes it too.
    canvas.scale(scale);
    final paths = _parsed.putIfAbsent(icon, () => [for (final d in icon.paths) parseSvgPath(d)]);
    for (final path in paths) {
      canvas.drawPath(path, paint);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(_IconPainter old) => old.icon != icon || old.color != color;
}
