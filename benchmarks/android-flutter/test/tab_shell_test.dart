import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/list_page.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app_harness.dart';

/// The tab shell: Home, Pages, Fields and Lab on a `NavigationBar`, one navigator for each tab
/// (the gallery's `tab_form.rs`).
void main() {
  Finder bar() => find.byType(NavigationBar);
  int chosen(WidgetTester t) => t.widget<NavigationBar>(bar()).selectedIndex;
  Future<void> tapTab(WidgetTester t, String label) async {
    await t.tap(find.descendant(of: bar(), matching: find.text(label)));
    await t.pumpAndSettle();
  }

  Future<void> openList(WidgetTester t) async {
    await t.tap(find.widgetWithText(ListTile, 'List').first);
    await t.pumpAndSettle();
  }

  testWidgets('the bar has four tabs, Home chosen', (t) async {
    await startWithRoute(t, '/');
    expect(bar(), findsOneWidget);
    for (final label in ['Home', 'Pages', 'Fields', 'Lab']) {
      expect(find.descendant(of: bar(), matching: find.text(label)), findsOneWidget);
    }
    expect(chosen(t), 0);
  });

  testWidgets('a tab opens its page', (t) async {
    await startWithRoute(t, '/');
    await tapTab(t, 'Pages');
    expect(chosen(t), 1);
    expect(largeBar('Pages'), findsOneWidget);
    await tapTab(t, 'Fields');
    expect(chosen(t), 2);
    expect(placeholder('Fields'), findsOneWidget);
    await tapTab(t, 'Lab');
    expect(placeholder('Lab'), findsOneWidget);
    await tapTab(t, 'Home');
    expect(find.text('Counter'), findsOneWidget);
  });

  testWidgets('a pushed page keeps the bar', (t) async {
    await startWithRoute(t, '/');
    await tapTab(t, 'Pages');
    await openList(t);
    expect(find.byType(ListPage), findsOneWidget);
    expect(bar(), findsOneWidget);
    expect(chosen(t), 1);
  });

  testWidgets('a tab switch drops the pushed pages', (t) async {
    await startWithRoute(t, '/');
    await openList(t);
    await tapTab(t, 'Lab');
    await tapTab(t, 'Home');
    expect(find.byType(ListPage), findsNothing);
    expect(find.text('Counter'), findsOneWidget);
  });

  testWidgets('Back pops, then shows Home, then leaves', (t) async {
    await startWithRoute(t, '/');
    await tapTab(t, 'Pages');
    await openList(t);
    var leaves = 0;
    leaves += await countLeaves(t, () async {
      await systemBack(t);
      expect(find.byType(ListPage), findsNothing);
      expect(chosen(t), 1);
      await systemBack(t);
      expect(chosen(t), 0);
      expect(find.text('Counter'), findsOneWidget);
    });
    expect(leaves, 0);
    leaves = await countLeaves(t, () async => systemBack(t));
    expect(leaves, 1);
  });

  testWidgets('Back pops a page pushed on Home', (t) async {
    await startWithRoute(t, '/');
    await openList(t);
    final leaves = await countLeaves(t, () async {
      await systemBack(t);
      expect(find.byType(ListPage), findsNothing);
      expect(find.text('Counter'), findsOneWidget);
    });
    expect(leaves, 0);
  });

  testWidgets('Back from a placeholder tab shows Home', (t) async {
    await startWithRoute(t, '/');
    await tapTab(t, 'Fields');
    await systemBack(t);
    expect(chosen(t), 0);
  });

  testWidgets('tapping the chosen tab pops to its root', (t) async {
    await startWithRoute(t, '/');
    await tapTab(t, 'Pages');
    await openList(t);
    await tapTab(t, 'Pages');
    expect(find.byType(ListPage), findsNothing);
    expect(largeBar('Pages'), findsOneWidget);
    expect(chosen(t), 1);
    // At the root a second tap does nothing.
    await tapTab(t, 'Pages');
    expect(largeBar('Pages'), findsOneWidget);
  });

  testWidgets('the bar hides while the keyboard is up', (t) async {
    await startWithRoute(t, '/');
    expect(bar(), findsOneWidget);
    t.view.viewInsets = const FakeViewPadding(bottom: 900);
    await t.pumpAndSettle();
    expect(bar(), findsNothing);
    t.view.resetViewInsets();
    await t.pumpAndSettle();
    expect(bar(), findsOneWidget);
  });

  testWidgets('the bar is a group named Tabs', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, '/');
    expect(find.bySemanticsLabel('Tabs'), findsWidgets);
    final node = t.getSemantics(find.descendant(of: bar(), matching: find.text('Pages')));
    expect(isSelectedNode(node), isFalse);
    semantics.dispose();
  });

  testWidgets('the engine is told when Back is the apps', (t) async {
    // On Android 16 the engine sends Back to Dart only while the framework's last word was
    // `setFrameworkHandlesBack(true)`; a nested navigator at its root says false.
    final words = <bool>[];
    t.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'SystemNavigator.setFrameworkHandlesBack') words.add(call.arguments as bool);
      return null;
    });
    addTearDown(() => t.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));
    t.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await startWithRoute(t, '/');
    expect(words.last, isFalse, reason: 'Home root: Back leaves the app');
    await tapTab(t, 'Pages');
    expect(words.last, isTrue, reason: 'Pages root');
    await openList(t);
    expect(words.last, isTrue, reason: 'List pushed');
    await tapTab(t, 'Fields');
    expect(words.last, isTrue, reason: 'Fields root');
    await tapTab(t, 'Lab');
    expect(words.last, isTrue, reason: 'Lab root');
    await tapTab(t, 'Home');
    expect(words.last, isFalse, reason: 'Home root again');
  });
}
