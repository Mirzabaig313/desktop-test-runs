import 'dart:ui' show Tristate;

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/large_bar.dart';
import 'package:fluttertwin/main.dart';
import 'package:fluttertwin/placeholder_page.dart';
import 'package:material_ui/material_ui.dart' show Text;

/// A 360 x 800 dp phone at 3.0 density, the shape the pages are laid out for.
void phone(WidgetTester t) {
  t.view.physicalSize = const Size(1080, 2400);
  t.view.devicePixelRatio = 3;
  addTearDown(t.view.reset);
}

/// Starts the app as the engine does after `MainActivity.getInitialRoute`.
Future<void> startWithRoute(WidgetTester t, String route) async {
  phone(t);
  t.binding.platformDispatcher.defaultRouteNameTestValue = route;
  addTearDown(t.binding.platformDispatcher.clearDefaultRouteNameTestValue);
  await t.pumpWidget(const FlutterTwinApp());
  await t.pumpAndSettle();
}

/// The system's Back, as the script's KEYCODE_BACK sends it. False when nothing handled it and
/// the app would leave.
Future<bool> systemBack(WidgetTester t) async {
  final handled = await t.binding.handlePopRoute();
  await t.pumpAndSettle();
  return handled;
}

/// The accessibility label of the node that holds [text].
String labelOf(WidgetTester t, Finder finder) => t.getSemantics(finder).label;

/// Every `SystemNavigator.pop` the app asked for while [body] ran: the app leaving.
Future<int> countLeaves(WidgetTester t, Future<void> Function() body) async {
  var leaves = 0;
  t.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
    if (call.method == 'SystemNavigator.pop') leaves++;
    return null;
  });
  addTearDown(() => t.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));
  await body();
  return leaves;
}

/// Whether the node is a switch that is on.
bool isOn(SemanticsNode node) => node.flagsCollection.isToggled == Tristate.isTrue;

/// Whether the node is selected.
bool isSelectedNode(SemanticsNode node) => node.flagsCollection.isSelected == Tristate.isTrue;

/// Whether the node can be used (an enabled state that is true).
bool isEnabledNode(SemanticsNode node) => node.flagsCollection.isEnabled == Tristate.isTrue;

/// Whether the node says it can be enabled or disabled at all.
bool hasEnabledState(SemanticsNode node) => node.flagsCollection.isEnabled != Tristate.none;

/// Scrolls [finder] into view and taps it: the Controls page is longer than a screen.
Future<void> tapVisible(WidgetTester t, Finder finder) async {
  await t.ensureVisible(finder);
  await t.pumpAndSettle();
  await t.tap(finder);
}

/// The large bar titled [title]. The bar builds its title twice, expanded and collapsed, so a
/// text finder would find a bar twice.
Finder largeBar(String title) => find.byWidgetPredicate((w) => w is LargeBar && w.title == title);

/// The placeholder page titled [title].
Finder placeholder(String title) =>
    find.byWidgetPredicate((w) => w is PlaceholderPage && w.title == title);

/// The Counter card's figure: the Number-sized text with [value] (a page row can show the same
/// digits in Caption).
Finder counter(int value) => find.byWidgetPredicate(
  (w) => w is Text && w.data == '$value' && w.style?.fontSize == 32,
);
