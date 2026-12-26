import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/main.dart';

/// `MainActivity.kt` hands Dart a route for the intent's `open` extra; the Dart side must know
/// every route it hands over, and nothing guards the Kotlin file but this test.
void main() {
  final source = File(
    'android/app/src/main/kotlin/dev/framebind/fluttertwin/MainActivity.kt',
  ).readAsStringSync();

  test('every open value has its route', () {
    final pairs = {
      for (final m in RegExp(r'"(\w+)" to "(/\w+)"').allMatches(source)) m.group(1)!: m.group(2)!,
    };
    expect(pairs, {
      'feed': feedRoute,
      'sheets': sheetsRoute,
      'transition': transitionRoute,
      'controls': controlsRoute,
    });
  });

  test('the activity doc names controls', () {
    expect(source, contains('`controls`'));
  });
}
