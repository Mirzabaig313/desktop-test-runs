import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart' show ThemeMode;

class AppState {
  final ValueNotifier<ThemeMode> themeMode = ValueNotifier(ThemeMode.system);

  final ValueNotifier<int> count = ValueNotifier(0);

  final ValueNotifier<bool> reduceMotion = ValueNotifier(false);

  void dispose() {
    themeMode.dispose();
    count.dispose();
    reduceMotion.dispose();
  }
}
