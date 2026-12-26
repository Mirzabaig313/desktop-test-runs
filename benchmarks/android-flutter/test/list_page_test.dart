import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/lucide.dart';
import 'package:fluttertwin/lucide_icon.dart';
import 'package:fluttertwin/list_page.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app_harness.dart';

/// The List page: search, four chips, rows with an avatar, swipe to delete with Undo, a long
/// press that selects, and Back that clears the selection first (the gallery's `list.rs`).
void main() {
  Future<void> openList(WidgetTester t) async {
    await startWithRoute(t, '/');
    await t.tap(find.widgetWithText(ListTile, 'List').first);
    await t.pumpAndSettle();
  }

  Finder checks() => find.byWidgetPredicate((w) => w is LucideIcon && w.icon == Lucide.check);

  testWidgets('the page reads bar, search, chips and rows', (t) async {
    await openList(t);
    expect(find.byType(ListPage), findsOneWidget);
    expect(find.text('List'), findsWidgets);
    expect(find.text('Search 10,000 rows'), findsOneWidget);
    for (final chip in ['All', 'Today', 'Starred', 'Archived']) {
      expect(find.widgetWithText(FilterChip, chip), findsOneWidget);
    }
    expect(t.widget<FilterChip>(find.widgetWithText(FilterChip, 'All')).selected, isTrue);
    expect(find.text('Row 1'), findsOneWidget);
    expect(find.text('Item 1 of 10,000'), findsOneWidget);
    expect(find.text('09:41'), findsOneWidget);
    expect(find.text('AL'), findsOneWidget);
    expect(find.text('Row 2'), findsOneWidget);
    expect(find.text('BM'), findsOneWidget);
  });

  testWidgets('rows are 68 dp tall', (t) async {
    await openList(t);
    final tile = find.ancestor(of: find.text('Row 1'), matching: find.byType(ListTile));
    expect(t.getSize(tile).height, 68);
  });

  testWidgets('a row is one node, its title', (t) async {
    final semantics = t.ensureSemantics();
    await openList(t);
    final row = t.getSemantics(find.text('Row 3'));
    expect((row.label, row.value, row.hint), ('Row 3', '', ''));
    semantics.dispose();
  });

  testWidgets('search keeps the rows that match', (t) async {
    await openList(t);
    await t.enterText(find.byType(TextField), '  ROW 10 ');
    await t.pump();
    expect(find.text('Row 10'), findsOneWidget);
    expect(find.text('Row 1'), findsNothing);
    expect(find.text('Row 100'), findsOneWidget);
  });

  testWidgets('the chips keep today, starred and archived', (t) async {
    await openList(t);
    await tapVisible(t, find.widgetWithText(FilterChip, 'Starred'));
    await t.pump();
    expect(find.text('Row 3'), findsOneWidget);
    expect(find.text('Row 1'), findsNothing);
    await tapVisible(t, find.widgetWithText(FilterChip, 'Archived'));
    await t.pump();
    expect(find.text('Row 5'), findsOneWidget);
    expect(find.text('Row 3'), findsNothing);
    await tapVisible(t, find.widgetWithText(FilterChip, 'Today'));
    await t.pump();
    expect(find.text('Row 1'), findsOneWidget);
  });

  testWidgets('search and chip combine, clearing resets', (t) async {
    await openList(t);
    await tapVisible(t, find.widgetWithText(FilterChip, 'Starred'));
    await t.enterText(find.byType(TextField), '1');
    await t.pump();
    expect(find.text('Row 12'), findsOneWidget);
    expect(find.text('Row 3'), findsNothing);
    await tapVisible(t, find.widgetWithText(FilterChip, 'All'));
    await t.tap(find.byTooltip('Clear search'));
    await t.pump();
    expect(find.text('Row 1'), findsOneWidget);
    expect(find.text('Row 2'), findsOneWidget);
  });

  testWidgets('a right swipe deletes and offers Undo', (t) async {
    await openList(t);
    await t.drag(find.text('Row 1'), const Offset(300, 0));
    await t.pumpAndSettle();
    expect(find.text('Row 1'), findsNothing);
    expect(find.text('Row 2'), findsOneWidget);
    expect(find.text('Row 1 deleted'), findsOneWidget);
    expect(find.text('Undo'), findsOneWidget);
  });

  testWidgets('Undo puts the row back at its place', (t) async {
    await openList(t);
    final top = t.getTopLeft(find.text('Row 1')).dy;
    await t.drag(find.text('Row 1'), const Offset(300, 0));
    await t.pumpAndSettle();
    await t.tap(find.text('Undo'));
    await t.pumpAndSettle();
    expect(find.text('Row 1'), findsOneWidget);
    expect(t.getTopLeft(find.text('Row 1')).dy, top);
    expect(t.getTopLeft(find.text('Row 2')).dy, greaterThan(top));
  });

  testWidgets('Undo brings back only its own row', (t) async {
    await openList(t);
    await t.drag(find.text('Row 1'), const Offset(300, 0));
    await t.pumpAndSettle();
    await t.drag(find.text('Row 2'), const Offset(300, 0));
    await t.pumpAndSettle();
    expect(find.text('Row 2 deleted'), findsOneWidget);
    await t.tap(find.text('Undo'));
    await t.pumpAndSettle();
    expect(find.text('Row 2'), findsOneWidget);
    expect(find.text('Row 1'), findsNothing);
  });

  testWidgets('long press selects, then taps toggle', (t) async {
    await openList(t);
    await t.tap(find.text('Row 2'));
    await t.pump();
    expect(checks(), findsNothing);
    await t.longPress(find.text('Row 2'));
    await t.pump();
    expect(checks(), findsOneWidget);
    await t.tap(find.text('Row 3'));
    await t.pump();
    expect(checks(), findsNWidgets(2));
    await t.tap(find.text('Row 2'));
    await t.pump();
    expect(checks(), findsOneWidget);
    await t.tap(find.text('Row 3'));
    await t.pump();
    expect(checks(), findsNothing);
    // Nothing is selected again: a tap does nothing.
    await t.tap(find.text('Row 4'));
    await t.pump();
    expect(checks(), findsNothing);
  });

  testWidgets('a selected row has one check, the avatars', (t) async {
    final semantics = t.ensureSemantics();
    await openList(t);
    await t.longPress(find.text('Row 2'));
    await t.pump();
    final tile = find.ancestor(of: find.text('Row 2'), matching: find.byType(ListTile));
    expect(find.descendant(of: tile, matching: checks()), findsOneWidget);
    expect(find.text('BM'), findsNothing);
    expect(isSelectedNode(t.getSemantics(find.text('Row 2'))), isTrue);
    semantics.dispose();
  });

  testWidgets('Back clears the selection before it pops', (t) async {
    await openList(t);
    await t.longPress(find.text('Row 2'));
    await t.pump();
    expect(await systemBack(t), isTrue);
    expect(find.byType(ListPage), findsOneWidget);
    expect(checks(), findsNothing);
    await systemBack(t);
    expect(find.byType(ListPage), findsNothing);
  });

  testWidgets('the Back arrow clears the selection too', (t) async {
    await openList(t);
    await t.longPress(find.text('Row 2'));
    await t.pump();
    await t.tap(find.byTooltip('Back'));
    await t.pumpAndSettle();
    expect(find.byType(ListPage), findsOneWidget);
    expect(checks(), findsNothing);
    await t.tap(find.byTooltip('Back'));
    await t.pumpAndSettle();
    expect(find.byType(ListPage), findsNothing);
  });

  testWidgets('List opens at the top after Back', (t) async {
    await openList(t);
    await t.drag(find.text('Row 2'), const Offset(0, -3000));
    await t.pumpAndSettle();
    expect(find.text('Row 1'), findsNothing);
    await systemBack(t);
    await t.tap(find.widgetWithText(ListTile, 'List').first);
    await t.pumpAndSettle();
    expect(find.text('Row 1'), findsOneWidget);
  });

  testWidgets('the tab bar goes with the keyboard', (t) async {
    await openList(t);
    expect(find.byType(NavigationBar), findsOneWidget);
    t.view.viewInsets = const FakeViewPadding(bottom: 900);
    await t.pumpAndSettle();
    expect(find.byType(NavigationBar), findsNothing);
  });
}
