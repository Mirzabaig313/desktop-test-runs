import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/lucide.dart';
import 'package:fluttertwin/svg_path.dart';

import 'support/framework_source.dart';

/// The twin's icon paths against the gallery's own (`icons/mod.rs`, generated from Lucide), and
/// the path-data reader that draws them (Flutter has none in the SDK).
void main() {
  final source = readFramework('crates/framebind-widgets/src/icons/mod.rs');

  /// The text of `pub const NAME: IconData = IconData::new(...);` for the icon [name].
  String constantOf(String name) {
    final rustName = name.toUpperCase().replaceAll('-', '_');
    final start = RegExp('pub const $rustName: IconData\\s*=\\s*IconData::new\\(').firstMatch(source);
    if (start == null) throw StateError('no icon $name');
    return source.substring(start.end, source.indexOf(');', start.end));
  }

  List<String> literals(String text) => [
    for (final m in RegExp(r'"((?:[^"\\])*)"').allMatches(text)) m.group(1)!,
  ];

  test('every icon has the gallery paths in order', () {
    for (final icon in Lucide.all) {
      final parsed = literals(constantOf(icon.name));
      expect(parsed.first, icon.name);
      expect(parsed.skip(1).toList(), icon.paths, reason: icon.name);
    }
  });

  test('every icon is 24 with stroke 2', () {
    for (final icon in Lucide.all) {
      final text = constantOf(icon.name);
      expect(text, contains('24.0'), reason: icon.name);
      expect(text, contains('Some(2.0)'), reason: icon.name);
    }
    expect(Lucide.viewbox, 24);
    expect(Lucide.strokeWidth, 2);
  });

  test('the twin has every icon the pages draw', () {
    final names = Lucide.all.map((i) => i.name).toSet();
    expect(names, hasLength(Lucide.all.length));
    expect(
      names,
      containsAll([
        'arrow-left', 'audio-waveform', 'check', 'chevron-right', 'ellipsis', 'flask-conical',
        'hand', 'house', 'layers', 'layout-grid', 'list', 'pencil', 'plug', 'refresh-cw', 'search',
        'settings', 'star', 'text-cursor-input', 'type', 'x',
      ]),
    );
  });

  test('every icon path stays in the box', () {
    for (final icon in Lucide.all) {
      for (final d in icon.paths) {
        final bounds = parseSvgPath(d).getBounds();
        expect(bounds.isEmpty && bounds.width == 0 && bounds.height == 0, isFalse, reason: icon.name);
        expect(bounds.left, greaterThanOrEqualTo(-0.01), reason: '${icon.name} $d');
        expect(bounds.top, greaterThanOrEqualTo(-0.01), reason: '${icon.name} $d');
        expect(bounds.right, lessThanOrEqualTo(24.01), reason: '${icon.name} $d');
        expect(bounds.bottom, lessThanOrEqualTo(24.01), reason: '${icon.name} $d');
      }
    }
  });

  test('relative and absolute lines make the same box', () {
    expect(parseSvgPath('M0 0h10v10').getBounds(), const Rect.fromLTRB(0, 0, 10, 10));
    expect(parseSvgPath('M0 0H10V10').getBounds(), const Rect.fromLTRB(0, 0, 10, 10));
    // Pairs after the first of an `m` are relative lines; after an `M`, absolute ones.
    expect(parseSvgPath('m1 1 2 2').getBounds(), const Rect.fromLTRB(1, 1, 3, 3));
    expect(parseSvgPath('M1 1 2 2').getBounds(), const Rect.fromLTRB(1, 1, 2, 2));
  });

  test('numbers run together as the icons write them', () {
    // ".245.96" is 0.245 then 0.96; "-1.755-2.96" is two numbers.
    final b = parseSvgPath('M0 0l.245.96').getBounds();
    expect(b.right, closeTo(0.245, 1e-6));
    expect(b.bottom, closeTo(0.96, 1e-6));
    final c = parseSvgPath('M5 5l-1.755-2.96').getBounds();
    expect(c.left, closeTo(3.245, 1e-6));
    expect(c.top, closeTo(2.04, 1e-6));
  });

  test('an arc with sweep 1 bulges up', () {
    final b = parseSvgPath('M0 0a5 5 0 0 1 10 0').getBounds();
    expect(b.top, closeTo(-5, 1e-6));
    expect(b.bottom, closeTo(0, 1e-6));
    final down = parseSvgPath('M0 0a5 5 0 0 0 10 0').getBounds();
    expect(down.bottom, closeTo(5, 1e-6));
  });

  test('close ends at the start, curves read', () {
    expect(parseSvgPath('M2 2h4v4z').contains(const Offset(3, 3)), isTrue);
    final b = parseSvgPath('M0 0c0 4 6 4 6 0').getBounds();
    expect(b.width, 6);
    expect(b.height, greaterThan(2));
  });

  test('bad commands and numbers are refused', () {
    expect(() => parseSvgPath('M0 0X1 1'), throwsFormatException);
    expect(() => parseSvgPath('M0'), throwsFormatException);
    expect(() => parseSvgPath('h5'), throwsFormatException);
  });
}
