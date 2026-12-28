import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/main.dart';
import 'package:fluttertwin/push_dim.dart';
import 'package:fluttertwin/theme.dart';
import 'package:fluttertwin/transition_page.dart';
import 'package:material_ui/material_ui.dart';

Future<void> startTransition(WidgetTester t) async {
  t.binding.platformDispatcher.defaultRouteNameTestValue = transitionRoute;
  addTearDown(t.binding.platformDispatcher.clearDefaultRouteNameTestValue);
  await t.pumpWidget(const FlutterTwinApp());
  await t.pumpAndSettle();
}

List<int> dimAlphas(WidgetTester t) => [
  for (final box in t.widgetList<ColoredBox>(find.byKey(pushDimKey))) (box.color.a * 255.0).round(),
];

void main() {
  test('the dim is 0.3 of black at full cover, in 8-bit steps', () {
    expect(pushDimAlpha(0), 0);
    expect(pushDimAlpha(1), 77);
    expect(pushDimAlpha(0.5), 38);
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
    expect(scaffold.backgroundColor, isNull);
    expect(appTheme(Brightness.light).scaffoldBackgroundColor, AppColors.light.background);
    expect(appTheme(Brightness.dark).scaffoldBackgroundColor, AppColors.dark.background);
    expect(
      find.descendant(of: find.byType(TextPage), matching: find.byKey(pushDimKey)),
      findsNothing,
    );
    await t.pumpAndSettle();
  });
}
