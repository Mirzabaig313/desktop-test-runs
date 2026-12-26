import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/feed_page.dart';
import 'package:fluttertwin/app_state.dart';
import 'package:fluttertwin/main.dart';
import 'package:fluttertwin/tab_shell.dart';

/// Starts the app as the engine does after `MainActivity.getInitialRoute`.
Future<void> startWithRoute(WidgetTester t, String route) async {
  t.binding.platformDispatcher.defaultRouteNameTestValue = route;
  addTearDown(t.binding.platformDispatcher.clearDefaultRouteNameTestValue);
  await t.pumpWidget(const FlutterTwinApp());
  await t.pumpAndSettle();
}

void main() {
  test('the route /feed chooses Feed, every other Home', () {
    final state = AppState();
    addTearDown(state.dispose);
    expect(firstPage('/feed', state), isA<FeedPage>());
    expect(firstPage('/', state), isA<TabShell>());
    expect(firstPage('/other', state), isA<TabShell>());
    expect(firstPage('', state), isA<TabShell>());
  });

  testWidgets('Feed is the only screen and shows Card 1 to Card 12', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, feedRoute);
    expect(find.byType(TabShell), findsNothing);
    expect(find.text('Gallery'), findsNothing);
    expect(find.text('Card 1'), findsOneWidget);
    expect(find.text('Open'), findsWidgets);
    // The accessibility tree reads the title as the text "Card n".
    expect(t.getSemantics(find.text('Card 1')).label, 'Card 1');

    await t.scrollUntilVisible(find.text('Card 12'), 300);
    expect(find.text('Card 12'), findsOneWidget);
    expect(t.getSemantics(find.text('Card 12')).label, 'Card 12');
    expect(find.text('Card 13'), findsNothing);

    // Nothing under the feed: Back is not handled, so the system leaves the app.
    expect(await t.binding.handlePopRoute(), isFalse);
    semantics.dispose();
  });

  testWidgets('without the extra the app opens Home', (t) async {
    await startWithRoute(t, '/');
    expect(find.text('Counter'), findsOneWidget);
    expect(find.byType(FeedPage), findsNothing);
  });

  testWidgets('another extra value is ignored', (t) async {
    // MainActivity keeps Flutter's own route for any value it does not know; a stray route
    // also gives Home.
    await startWithRoute(t, '/other');
    expect(find.text('Counter'), findsOneWidget);
    expect(find.byType(FeedPage), findsNothing);
  });
}
