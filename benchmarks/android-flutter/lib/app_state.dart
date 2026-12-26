import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart' show ThemeMode;

/// What the pages share and keep across a tab switch, as the gallery's `Gallery` state does: the
/// theme the app shows, the Counter's value and the app's own choice of reduced motion. A page
/// that is pushed keeps its own state (the List's is freed when it pops).
class AppState {
  /// The theme chosen on Home; the app rebuilds its theme from it.
  final ValueNotifier<ThemeMode> themeMode = ValueNotifier(ThemeMode.system);

  /// The Counter card's value.
  final ValueNotifier<int> count = ValueNotifier(0);

  /// The Reduce motion row's choice; the app tells Flutter's animations through it.
  final ValueNotifier<bool> reduceMotion = ValueNotifier(false);

  void dispose() {
    themeMode.dispose();
    count.dispose();
    reduceMotion.dispose();
  }
}
