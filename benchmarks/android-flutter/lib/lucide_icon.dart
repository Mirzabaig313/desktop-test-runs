import 'package:material_ui/material_ui.dart';

import 'lucide.dart';
import 'svg_path.dart';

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
