import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/theme.dart';
import 'package:material_ui/material_ui.dart';

import 'support/framework_source.dart';

/// The tokens against the framework's own (soft.rs for the colours and the type scale, theme.rs
/// for the spacing and the radii), so a token change there fails here.
void main() {
  final theme = readFramework('crates/framebind-widgets/src/theme.rs');
  final soft = readFramework('crates/framebind-widgets/src/soft.rs');

  /// The body of `const NAME: Type = Type { ... };` in [source].
  String block(String source, String name) {
    final start = RegExp('const $name: \\w+ = \\w+ \\{').firstMatch(source);
    if (start == null) throw StateError('no const $name');
    return source.substring(start.end, source.indexOf('\n};', start.end));
  }

  /// soft.rs's named colours: `const ZINC_50: Rgba = Rgba(250, 250, 250, 255);`.
  final named = {
    for (final m in RegExp(
      r'const (\w+): Rgba = Rgba\((\d+), (\d+), (\d+), (\d+)\);',
    ).allMatches(soft))
      m.group(1)!: Color.fromARGB(
        int.parse(m.group(5)!),
        int.parse(m.group(2)!),
        int.parse(m.group(3)!),
        int.parse(m.group(4)!),
      ).toARGB32(),
  };

  /// The colours of soft.rs's `LIGHT` or `DARK`, by field: a named constant or a literal.
  Map<String, int> colors(String name) => {
    for (final m in RegExp(
      r'(\w+): (?:([A-Z][A-Z0-9_]*)|Rgba\((\d+), (\d+), (\d+), (\d+)\)),',
    ).allMatches(block(soft, name)))
      m.group(1)!: m.group(2) != null
          ? named[m.group(2)!] ?? (throw StateError('no colour ${m.group(2)}'))
          : Color.fromARGB(
              int.parse(m.group(6)!),
              int.parse(m.group(3)!),
              int.parse(m.group(4)!),
              int.parse(m.group(5)!),
            ).toARGB32(),
  };

  Map<String, int> ours(AppColors c) => {
    'background': c.background.toARGB32(),
    'surface': c.surface.toARGB32(),
    'surface_pressed': c.surfacePressed.toARGB32(),
    'on_surface': c.onSurface.toARGB32(),
    'on_surface_muted': c.onSurfaceMuted.toARGB32(),
    'primary': c.primary.toARGB32(),
    'on_primary': c.onPrimary.toARGB32(),
    'outline': c.outline.toARGB32(),
    'danger': c.danger.toARGB32(),
    'scrim': c.scrim.toARGB32(),
    'primary_fill': c.primaryFill.toARGB32(),
    'separator': c.separator.toARGB32(),
    'segment_track': c.segmentTrack.toARGB32(),
    'segment_thumb': c.segmentThumb.toARGB32(),
    'on_segment_track': c.onSegmentTrack.toARGB32(),
    'field_border': c.fieldBorder.toARGB32(),
    'switch_on': c.switchOn.toARGB32(),
    'switch_off': c.switchOff.toARGB32(),
    'switch_knob': c.switchKnob.toARGB32(),
    'tile_blue': c.tileBlue.toARGB32(),
    'tile_orange': c.tileOrange.toARGB32(),
    'tile_purple': c.tilePurple.toARGB32(),
    'tile_indigo': c.tileIndigo.toARGB32(),
    'tile_green': c.tileGreen.toARGB32(),
    'on_tile': c.onTile.toARGB32(),
    'accent_tint': c.accentTint.toARGB32(),
    'accent_tint_strong': c.accentTintStrong.toARGB32(),
    'on_surface_faint': c.onSurfaceFaint.toARGB32(),
    'icon': c.icon.toARGB32(),
    'chip_on': c.chipOn.toARGB32(),
    'on_chip_on': c.onChipOn.toARGB32(),
    'fill_pressed': c.fillPressed.toARGB32(),
  };

  /// What the twin copies of a theme's colours: the roles it uses, no others.
  Map<String, int> copied(String name) {
    final all = colors(name);
    return {
      for (final key in ours(AppColors.light).keys)
        key: all[key] ?? (throw StateError('no field $key in $name')),
    };
  }

  test('colours match soft.rs', () {
    expect(ours(AppColors.light), copied('LIGHT'));
    expect(ours(AppColors.dark), copied('DARK'));
  });

  test('the tonal fill follows the theme', () {
    // `soft_theme` sets `Controls::tonal_fill` to `Surface` in light and `Fill` in dark.
    expect(AppColors.light.tonalFill, AppColors.light.surface);
    expect(AppColors.dark.tonalFill, AppColors.dark.surfacePressed);
    expect(AppColors.light.surfacePressed.toARGB32(), colors('LIGHT')['fill']);
    expect(AppColors.dark.surfacePressed.toARGB32(), colors('DARK')['fill']);
  });

  test('type scale matches TYPE_TOUCH', () {
    // soft.rs's `TYPE_TOUCH`: five `style(size, line dp, weight)` calls, title first.
    final start = soft.indexOf('const TYPE_TOUCH: TypeScale');
    expect(start, greaterThanOrEqualTo(0));
    final scale = [
      for (final m in RegExp(
        r'style\(([\d.]+), ([\d.]+), (\d+)\)',
      ).allMatches(soft.substring(start, soft.indexOf(');', start))))
        (double.parse(m.group(1)!), double.parse(m.group(2)!), int.parse(m.group(3)!)),
    ];
    expect(scale, hasLength(5));
    const t = AppType.scale;
    expect([for (final s in t) (s.size, s.line, s.weight)], scale);
  });

  test('display and number match soft.rs', () {
    (double, double, int) touch(String name) {
      final m = RegExp(
        'const $name: TypeStyle = style\\(([\\d.]+), ([\\d.]+), (\\d+)\\);',
      ).firstMatch(soft);
      if (m == null) throw StateError('no const $name');
      return (double.parse(m.group(1)!), double.parse(m.group(2)!), int.parse(m.group(3)!));
    }

    expect(touch('DISPLAY_TOUCH'), (AppType.display.size, AppType.display.line, AppType.display.weight));
    expect(touch('NUMBER_TOUCH'), (AppType.number.size, AppType.number.line, AppType.number.weight));
  });

  test('a type role has size, line, weight', () {
    final style = AppType.headline.style;
    expect(style.fontSize, 16);
    expect(style.height! * style.fontSize!, closeTo(22, 1e-9));
    expect(style.fontWeight, FontWeight.w600);
    expect(style.letterSpacing, 0);
  });

  test('material text slots hold the gallery roles', () {
    final type = appTheme(Brightness.light).textTheme;
    expect(type.headlineMedium!.fontSize, AppType.display.size);
    expect(type.titleLarge!.fontSize, AppType.title.size);
    expect(type.titleMedium!.fontSize, AppType.headline.size);
    expect(type.bodyLarge!.fontSize, AppType.body.size);
    expect(type.labelLarge!.fontSize, AppType.label.size);
    expect(type.bodySmall!.fontSize, AppType.caption.size);
  });

  test('space and radius match the framework', () {
    Map<String, double> numbers(String name) => {
      for (final m in RegExp(r'(\w+): ([\d.]+),').allMatches(block(theme, name)))
        m.group(1)!: double.parse(m.group(2)!),
    };
    expect(numbers('SPACE'), {
      'xs': Space.xs,
      's': Space.s,
      'm': Space.m,
      'l': Space.l,
      'xl': Space.xl,
    });
    expect(numbers('RADIUS'), {
      's': Space.radiusS,
      'm': Space.radiusM,
      'l': Space.radiusL,
      'full': Space.radiusFull,
    });
  });

  test('the theme maps colours onto the scheme', () {
    for (final (brightness, c) in [
      (Brightness.light, AppColors.light),
      (Brightness.dark, AppColors.dark),
    ]) {
      final data = appTheme(brightness);
      expect(data.colorScheme.primary, c.primary);
      expect(data.colorScheme.surface, c.surface);
      expect(data.scaffoldBackgroundColor, c.background);
    }
  });
}
