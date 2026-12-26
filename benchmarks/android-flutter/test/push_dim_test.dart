import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/main.dart';
import 'package:fluttertwin/push_dim.dart';
import 'package:fluttertwin/theme.dart';
import 'package:fluttertwin/transition_page.dart';
import 'package:material_ui/material_ui.dart';

// What a push draws besides the slide, the gallery's way (navigator.rs): the pushed page on the
// theme background, and black over the page below at 0.3 times how much of it the pushed page
// covers, in 8-bit steps.

Future<void> startTransition(WidgetTester t) async {
  t.binding.platformDispatcher.defaultRouteNameTestValue = transitionRoute;
  addTearDown(t.binding.platformDispatcher.clearDefaultRouteNameTestValue);
  await t.pumpWidget(const FlutterTwinApp());
  await t.pumpAndSettle();
}

/// The alpha (0 to 255) of every dim on screen.
List<int> dimAlphas(WidgetTester t) => [
  for (final box in t.widgetList<ColoredBox>(find.byKey(pushDimKey))) (box.color.a * 255.0).round(),
];

void main() {
  test('the dim is 0.3 of black at full cover, in 8-bit steps', () {
    expect(pushDimAlpha(0), 0);
    // 0.3 * 255 = 76.5, which the gallery rounds to 77.
    expect(pushDimAlpha(1), 77);
    // 0.3 * 0.5 * 255 = 38.25.
    expect(pushDimAlpha(0.5), 38);
    // The gallery's slide frame 3: a dim alpha of 0.067 is 17 of 255.
    expect(pushDimAlpha(0.2233), 17);
  });

  test('a cover outside 0 to 1 is clamped and one that is not a number dims nothing', () {
    expect(pushDimAlpha(-0.2), 0);
    expect(pushDimAlpha(1.4), 77);
    expect(pushDimAlpha(double.nan), 0);
    expect(pushDimAlpha(double.negativeInfinity), 0);
    expect(pushDimAlpha(double.infinity), 0);
  });

  testWidgets('the page below is dimmed while a page is pushed and not at rest', (t) async {
    await startTransition(t);
    expect(dimAlphas(t), isEmpty);

    await t.tap(find.text('Open').first);
    await t.pump();
    await t.pump(const Duration(milliseconds: 100));
    final during = dimAlphas(t);
    expect(during, hasLength(1));
    expect(during.single, inInclusiveRange(1, 77));
    expect(find.byType(TextPage), findsOneWidget);

    await t.pumpAndSettle();
    expect(dimAlphas(t), isEmpty);
  });

  testWidgets('the dim comes off again while the page pops', (t) async {
    await startTransition(t);
    await t.tap(find.text('Open').first);
    await t.pumpAndSettle();
    expect(await t.binding.handlePopRoute(), isTrue);
    await t.pump();
    await t.pump(const Duration(milliseconds: 100));
    final during = dimAlphas(t);
    expect(during, hasLength(1));
    expect(during.single, inInclusiveRange(1, 77));
    await t.pumpAndSettle();
    expect(dimAlphas(t), isEmpty);
  });

  testWidgets('the pushed page is on the theme background and is not dimmed', (t) async {
    await startTransition(t);
    await t.tap(find.text('Open').first);
    await t.pump();
    await t.pump(const Duration(milliseconds: 100));
    final scaffold = t.widget<Scaffold>(
      find.ancestor(of: find.byType(TextPage), matching: find.byType(Scaffold)).first,
    );
    // No own colour: the Scaffold takes the theme's, which is the gallery's background role.
    expect(scaffold.backgroundColor, isNull);
    expect(appTheme(Brightness.light).scaffoldBackgroundColor, AppColors.light.background);
    expect(appTheme(Brightness.dark).scaffoldBackgroundColor, AppColors.dark.background);
    // Only the page below carries a dim: the one on top has none.
    expect(
      find.descendant(of: find.byType(TextPage), matching: find.byKey(pushDimKey)),
      findsNothing,
    );
    await t.pumpAndSettle();
  });
}
