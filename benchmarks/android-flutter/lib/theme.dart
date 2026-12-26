import 'package:material_ui/material_ui.dart';

import 'push_dim.dart';

// The gallery's default look, Soft: its colour roles and type scale (crates/framebind-widgets/
// src/soft.rs, `Touch` density), the same values as the Compose twin's Tokens.kt, and Material 3
// themes built from them. test/theme_test.dart reads soft.rs and theme.rs and fails when a value
// here differs.

/// One colour per role of the gallery's `ColorRole` that the twin draws.
class AppColors {
  const AppColors({
    required this.background,
    required this.surface,
    required this.surfacePressed,
    required this.onSurface,
    required this.onSurfaceMuted,
    required this.primary,
    required this.onPrimary,
    required this.outline,
    required this.danger,
    required this.scrim,
    required this.primaryFill,
    required this.separator,
    required this.tonalFill,
    required this.segmentTrack,
    required this.segmentThumb,
    required this.onSegmentTrack,
    required this.fieldBorder,
    required this.switchOn,
    required this.switchOff,
    required this.switchKnob,
    required this.tileBlue,
    required this.tileOrange,
    required this.tilePurple,
    required this.tileIndigo,
    required this.tileGreen,
    required this.onTile,
    required this.accentTint,
    required this.accentTintStrong,
    required this.onSurfaceFaint,
    required this.icon,
    required this.chipOn,
    required this.onChipOn,
    required this.fillPressed,
  });

  final Color background;
  final Color surface;
  final Color surfacePressed;
  final Color onSurface;
  final Color onSurfaceMuted;
  final Color primary;
  final Color onPrimary;
  final Color outline;
  final Color danger;
  final Color scrim;
  final Color primaryFill;
  final Color separator;
  final Color tonalFill;
  final Color segmentTrack;
  final Color segmentThumb;
  final Color onSegmentTrack;
  final Color fieldBorder;
  final Color switchOn;
  final Color switchOff;
  final Color switchKnob;
  final Color tileBlue;
  final Color tileOrange;
  final Color tilePurple;
  final Color tileIndigo;
  final Color tileGreen;
  final Color onTile;
  final Color accentTint;
  final Color accentTintStrong;
  final Color onSurfaceFaint;
  final Color icon;
  final Color chipOn;
  final Color onChipOn;
  final Color fillPressed;

  static const light = AppColors(
    background: Color.fromARGB(255, 250, 250, 250),
    surface: Color.fromARGB(255, 255, 255, 255),
    surfacePressed: Color.fromARGB(255, 244, 244, 245),
    onSurface: Color.fromARGB(255, 24, 24, 27),
    onSurfaceMuted: Color.fromARGB(255, 113, 113, 122),
    primary: Color.fromARGB(255, 79, 70, 229),
    onPrimary: Color.fromARGB(255, 255, 255, 255),
    outline: Color.fromARGB(255, 212, 212, 216),
    danger: Color.fromARGB(255, 220, 38, 38),
    scrim: Color.fromARGB(102, 9, 9, 11),
    primaryFill: Color.fromARGB(255, 79, 70, 229),
    separator: Color.fromARGB(255, 228, 228, 231),
    tonalFill: Color.fromARGB(255, 255, 255, 255),
    segmentTrack: Color.fromARGB(255, 244, 244, 245),
    segmentThumb: Color.fromARGB(255, 255, 255, 255),
    onSegmentTrack: Color.fromARGB(255, 82, 82, 91),
    fieldBorder: Color.fromARGB(255, 113, 113, 122),
    switchOn: Color.fromARGB(255, 79, 70, 229),
    switchOff: Color.fromARGB(255, 113, 113, 122),
    switchKnob: Color.fromARGB(255, 255, 255, 255),
    tileBlue: Color.fromARGB(255, 244, 244, 245),
    tileOrange: Color.fromARGB(255, 244, 244, 245),
    tilePurple: Color.fromARGB(255, 244, 244, 245),
    tileIndigo: Color.fromARGB(255, 244, 244, 245),
    tileGreen: Color.fromARGB(255, 244, 244, 245),
    onTile: Color.fromARGB(255, 63, 63, 70),
    accentTint: Color.fromARGB(20, 79, 70, 229),
    accentTintStrong: Color.fromARGB(36, 79, 70, 229),
    onSurfaceFaint: Color.fromARGB(255, 161, 161, 170),
    icon: Color.fromARGB(255, 63, 63, 70),
    chipOn: Color.fromARGB(255, 24, 24, 27),
    onChipOn: Color.fromARGB(255, 250, 250, 250),
    fillPressed: Color.fromARGB(255, 228, 228, 231),
  );

  static const dark = AppColors(
    background: Color.fromARGB(255, 9, 9, 11),
    surface: Color.fromARGB(255, 24, 24, 27),
    surfacePressed: Color.fromARGB(255, 39, 39, 42),
    onSurface: Color.fromARGB(255, 250, 250, 250),
    onSurfaceMuted: Color.fromARGB(255, 161, 161, 170),
    primary: Color.fromARGB(255, 129, 140, 248),
    onPrimary: Color.fromARGB(255, 255, 255, 255),
    outline: Color.fromARGB(255, 63, 63, 70),
    danger: Color.fromARGB(255, 248, 113, 113),
    scrim: Color.fromARGB(153, 0, 0, 0),
    primaryFill: Color.fromARGB(255, 79, 70, 229),
    separator: Color.fromARGB(255, 39, 39, 42),
    tonalFill: Color.fromARGB(255, 39, 39, 42),
    segmentTrack: Color.fromARGB(255, 9, 9, 11),
    segmentThumb: Color.fromARGB(255, 39, 39, 42),
    onSegmentTrack: Color.fromARGB(255, 161, 161, 170),
    fieldBorder: Color.fromARGB(255, 113, 113, 122),
    switchOn: Color.fromARGB(255, 99, 102, 241),
    switchOff: Color.fromARGB(255, 113, 113, 122),
    switchKnob: Color.fromARGB(255, 255, 255, 255),
    tileBlue: Color.fromARGB(255, 39, 39, 42),
    tileOrange: Color.fromARGB(255, 39, 39, 42),
    tilePurple: Color.fromARGB(255, 39, 39, 42),
    tileIndigo: Color.fromARGB(255, 39, 39, 42),
    tileGreen: Color.fromARGB(255, 39, 39, 42),
    onTile: Color.fromARGB(255, 212, 212, 216),
    accentTint: Color.fromARGB(31, 129, 140, 248),
    accentTintStrong: Color.fromARGB(51, 129, 140, 248),
    onSurfaceFaint: Color.fromARGB(255, 113, 113, 122),
    icon: Color.fromARGB(255, 212, 212, 216),
    chipOn: Color.fromARGB(255, 250, 250, 250),
    onChipOn: Color.fromARGB(255, 9, 9, 11),
    fillPressed: Color.fromARGB(255, 63, 63, 70),
  );


  /// The colours of the theme on screen.
  static AppColors of(BuildContext context) =>
      Theme.of(context).brightness == Brightness.dark ? dark : light;
}

/// Spacing steps and radii in dp (theme.rs `SPACE` and `RADIUS`), the smallest touch target.
abstract final class Space {
  static const double xs = 4;
  static const double s = 8;
  static const double m = 12;
  static const double l = 16;
  static const double xl = 24;
  static const double radiusS = 8;
  static const double radiusM = 12;
  static const double radiusL = 16;
  static const double radiusFull = 999;
  static const double minTouch = 48;
}

/// A type role: size in logical pixels (sp at font scale 1.0), the line height in dp and the
/// weight, as soft.rs's `style(size, line, weight)`.
class TypeSpec {
  const TypeSpec(this.size, this.line, this.weight);

  final double size;
  final double line;
  final int weight;

  /// The style: the line height as a factor of the size, no letter spacing, the platform's
  /// default family.
  TextStyle get style => TextStyle(
    fontSize: size,
    height: line / size,
    fontWeight: FontWeight.values[weight ~/ 100 - 1],
    letterSpacing: 0,
  );
}

/// Soft's `Touch` type scale and its two extra roles.
abstract final class AppType {
  static const title = TypeSpec(20, 26, 600);
  static const headline = TypeSpec(16, 22, 600);
  static const body = TypeSpec(16, 24, 400);
  static const label = TypeSpec(15, 20, 500);
  static const caption = TypeSpec(13, 18, 400);

  /// A page's large title (`DISPLAY_TOUCH`).
  static const display = TypeSpec(28, 34, 600);

  /// A large figure (`NUMBER_TOUCH`).
  static const number = TypeSpec(32, 36, 600);

  /// The five roles of `TYPE_TOUCH`, title first.
  static const scale = [title, headline, body, label, caption];
}

/// The gallery's roles in Material's slots, as the Compose twin maps them: Display as
/// headlineMedium (the slot Material's large app bar sets its expanded title in), Title as
/// titleLarge, Headline as titleMedium, Body as bodyLarge, Label as labelLarge, Caption as
/// bodySmall.
final TextTheme _textTheme = TextTheme(
  headlineMedium: AppType.display.style,
  titleLarge: AppType.title.style,
  titleMedium: AppType.headline.style,
  bodyLarge: AppType.body.style,
  labelLarge: AppType.label.style,
  bodySmall: AppType.caption.style,
);

/// Material 3 with the gallery's colours and type, light or dark.
ThemeData appTheme(Brightness brightness) {
  final c = brightness == Brightness.dark ? AppColors.dark : AppColors.light;
  final scheme = ColorScheme(
    brightness: brightness,
    primary: c.primary,
    onPrimary: c.onPrimary,
    secondary: c.primary,
    onSecondary: c.onPrimary,
    error: c.danger,
    onError: c.onPrimary,
    surface: c.surface,
    onSurface: c.onSurface,
    onSurfaceVariant: c.onSurfaceMuted,
    outline: c.outline,
    outlineVariant: c.separator,
    surfaceTint: c.surface,
  );
  return ThemeData(
    useMaterial3: true,
    colorScheme: scheme,
    scaffoldBackgroundColor: c.background,
    pageTransitionsTheme: const PageTransitionsTheme(
      builders: {TargetPlatform.android: DimmedPageTransitionsBuilder()},
    ),
    textTheme: _textTheme.apply(bodyColor: c.onSurface, displayColor: c.onSurface),
  );
}
