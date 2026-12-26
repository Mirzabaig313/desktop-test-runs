import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/feed_page.dart';
import 'package:fluttertwin/footer.dart';
import 'package:fluttertwin/app_state.dart';
import 'package:fluttertwin/main.dart';
import 'package:fluttertwin/sheets_page.dart';
import 'package:fluttertwin/tab_shell.dart';
import 'package:fluttertwin/transition_page.dart';
import 'package:material_ui/material_ui.dart';

/// Starts the app as the engine does after `MainActivity.getInitialRoute`.
Future<void> startWithRoute(WidgetTester t, String route) async {
  t.binding.platformDispatcher.defaultRouteNameTestValue = route;
  addTearDown(t.binding.platformDispatcher.clearDefaultRouteNameTestValue);
  await t.pumpWidget(const FlutterTwinApp());
  await t.pumpAndSettle();
}

String label(WidgetTester t, String text) => t.getSemantics(find.text(text)).label;

void main() {
  test('the Sheets and Transition routes choose pages', () {
    final state = AppState();
    addTearDown(state.dispose);
    expect(firstPage('/sheets', state), isA<SheetsPage>());
    expect(firstPage('/transition', state), isA<TransitionPage>());
    expect(firstPage('/Sheets', state), isA<TabShell>());
    expect(firstPage('/other', state), isA<TabShell>());
  });

  testWidgets('Sheets starts with the sheet shown and the dialog closed', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, sheetsRoute);
    expect(find.byType(TabShell), findsNothing);
    expect(find.byType(FeedPage), findsOneWidget);
    expect(find.text('Card 1'), findsOneWidget);
    expect(label(t, 'Sheet'), 'Sheet');
    expect(
      label(t, 'An opaque sheet over the lower part of the page.'),
      'An opaque sheet over the lower part of the page.',
    );
    expect(label(t, 'Done'), 'Done');
    expect(find.text('Fixture dialog'), findsNothing);

    semantics.dispose();
  });

  testWidgets('the sheet covers 60% of the window, bars included', (t) async {
    // System bars of 24 dp above and 48 dp below, as on a phone with a gesture bar.
    t.view.padding = const FakeViewPadding(top: 72, bottom: 144);
    t.view.viewPadding = const FakeViewPadding(top: 72, bottom: 144);
    addTearDown(t.view.reset);
    await startWithRoute(t, sheetsRoute);
    final window = t.view.physicalSize / t.view.devicePixelRatio;
    final sheet = t.getRect(
      find.ancestor(of: find.text('Sheet'), matching: find.byType(Material)).first,
    );
    expect(sheet.height, closeTo(window.height * 0.6, 0.01));
    expect(sheet.bottom, window.height);
    expect(sheet.left, 0);
    expect(sheet.width, window.width);
    // The footer sits above the system bar and under the sheet.
    final footer = t.getRect(find.byType(FooterLine));
    expect(footer.bottom, window.height - 48);
    expect(footer.top, greaterThan(sheet.top));
    // The feed keeps the safe area above it.
    expect(t.getRect(find.text('Card 1')).top, greaterThanOrEqualTo(24));
  });

  testWidgets('Done opens the dialog and Close closes it', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, sheetsRoute);
    await t.tap(find.text('Done'));
    await t.pumpAndSettle();
    expect(label(t, 'Fixture dialog'), 'Fixture dialog');
    expect(
      label(t, 'A dialog over the sheet and the cards.'),
      'A dialog over the sheet and the cards.',
    );
    expect(label(t, 'Close'), 'Close');

    await t.tap(find.text('Close'));
    await t.pumpAndSettle();
    expect(find.text('Fixture dialog'), findsNothing);
    expect(find.text('Sheet'), findsOneWidget);

    // The driver repeats the pair.
    await t.tap(find.text('Done'));
    await t.pumpAndSettle();
    expect(find.text('Fixture dialog'), findsOneWidget);
    await t.tap(find.text('Close'));
    await t.pumpAndSettle();
    expect(find.text('Fixture dialog'), findsNothing);
    semantics.dispose();
  });

  testWidgets('Open pushes the text page and Back pops to the feed', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, transitionRoute);
    expect(find.byType(TabShell), findsNothing);
    expect(label(t, 'Card 1'), 'Card 1');
    expect(find.byType(TextPage), findsNothing);

    await t.tap(find.text('Open').first);
    await t.pumpAndSettle();
    expect(find.byType(TextPage), findsOneWidget);
    expect(find.textContaining('The first paragraph of the fixture page'), findsWidgets);
    expect(find.text('Card 1'), findsNothing);

    expect(await t.binding.handlePopRoute(), isTrue);
    await t.pumpAndSettle();
    expect(find.byType(TextPage), findsNothing);
    expect(find.text('Card 1'), findsOneWidget);

    // A second round, as the driver repeats it, then Back on the feed leaves the app.
    await t.tap(find.text('Open').first);
    await t.pumpAndSettle();
    expect(find.byType(TextPage), findsOneWidget);
    expect(await t.binding.handlePopRoute(), isTrue);
    await t.pumpAndSettle();
    expect(await t.binding.handlePopRoute(), isFalse);
    semantics.dispose();
  });
}
