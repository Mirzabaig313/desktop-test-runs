import 'dart:ui' show Tristate;

import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/large_bar.dart';
import 'package:fluttertwin/main.dart';
import 'package:fluttertwin/placeholder_page.dart';
import 'package:material_ui/material_ui.dart' show Text;

void phone(WidgetTester t) {
  t.view.physicalSize = const Size(1080, 2400);
  t.view.devicePixelRatio = 3;
  addTearDown(t.view.reset);
}

Future<void> startWithRoute(WidgetTester t, String route) async {
  phone(t);
  t.binding.platformDispatcher.defaultRouteNameTestValue = route;
  addTearDown(t.binding.platformDispatcher.clearDefaultRouteNameTestValue);
  await t.pumpWidget(const FlutterTwinApp());
  await t.pumpAndSettle();
}

Future<bool> systemBack(WidgetTester t) async {
  final handled = await t.binding.handlePopRoute();
  await t.pumpAndSettle();
  return handled;
}

String labelOf(WidgetTester t, Finder finder) => t.getSemantics(finder).label;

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

bool isOn(SemanticsNode node) => node.flagsCollection.isToggled == Tristate.isTrue;

bool isSelectedNode(SemanticsNode node) => node.flagsCollection.isSelected == Tristate.isTrue;

bool isEnabledNode(SemanticsNode node) => node.flagsCollection.isEnabled == Tristate.isTrue;

bool hasEnabledState(SemanticsNode node) => node.flagsCollection.isEnabled != Tristate.none;

Future<void> tapVisible(WidgetTester t, Finder finder) async {
  await t.ensureVisible(finder);
  await t.pumpAndSettle();
  await t.tap(finder);
}

Finder largeBar(String title) => find.byWidgetPredicate((w) => w is LargeBar && w.title == title);

Finder placeholder(String title) =>
    find.byWidgetPredicate((w) => w is PlaceholderPage && w.title == title);

Finder counter(int value) => find.byWidgetPredicate(
  (w) => w is Text && w.data == '$value' && w.style?.fontSize == 32,
);
