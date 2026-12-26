import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/avatar.dart';
import 'package:fluttertwin/controls_fixtures.dart';
import 'package:fluttertwin/controls_page.dart';
import 'package:fluttertwin/control_tokens.dart';
import 'package:fluttertwin/large_bar.dart';
import 'package:fluttertwin/lucide.dart';
import 'package:fluttertwin/lucide_icon.dart';
import 'package:fluttertwin/main.dart';
import 'package:fluttertwin/search_field.dart';
import 'package:fluttertwin/soft_switch.dart';
import 'package:fluttertwin/tab_shell.dart';
import 'package:fluttertwin/theme.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app_harness.dart';

/// The Controls page (`--es open controls`): the gallery's Controls section in Material 3 and
/// Soft's tokens, each control in its states.
void main() {
  Finder track() => find.byKey(switchTrackKey);
  Finder checks() => find.byWidgetPredicate((w) => w is LucideIcon && w.icon == Lucide.check);

  testWidgets('the route controls is the only screen', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(find.byType(ControlsPage), findsOneWidget);
    expect(find.byType(TabShell), findsNothing);
    expect(await systemBack(t), isFalse);
  });

  testWidgets('every card shows its header and texts', (t) async {
    await startWithRoute(t, controlsRoute);
    // A text is drawn, or it names a part (a Semantics label or a tooltip: the semantics tree
    // leaves out what is scrolled away, the widget tree does not). A selected avatar draws a
    // check where its initials would be.
    bool shown(String text) =>
        find.text(text).evaluate().isNotEmpty ||
        find.byTooltip(text).evaluate().isNotEmpty ||
        find.byWidgetPredicate((w) => w is Semantics && w.properties.label == text).evaluate().isNotEmpty ||
        find.byWidgetPredicate((w) => w is Avatar && w.initials == text).evaluate().isNotEmpty;
    for (final card in ControlsFixtures.cards) {
      expect(find.text(card.title), findsOneWidget, reason: card.title);
      expect(find.text(card.status), findsOneWidget, reason: card.status);
      for (final text in card.texts) {
        expect(shown(text), isTrue, reason: '${card.file}: "$text"');
      }
    }
  });

  testWidgets('the cards run in the gallerys order', (t) async {
    await startWithRoute(t, controlsRoute);
    double? above;
    for (final card in ControlsFixtures.cards) {
      final top = t.getTopLeft(find.text(card.title)).dy;
      if (above != null) expect(top, greaterThan(above), reason: card.title);
      above = top;
    }
  });

  testWidgets('every switch is 44 by 26', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(track(), findsNWidgets(4 + 2 + 1));
    for (final e in track().evaluate()) {
      expect(t.getSize(find.byElementPredicate((x) => x == e)), const Size(44, 26));
    }
  });

  testWidgets('switch states start as the gallerys', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, controlsRoute);
    for (final (label, on, enabled) in ControlsFixtures.switchStates) {
      final node = t.getSemantics(find.bySemanticsLabel('$label switch'));
      expect(isOn(node), on, reason: label);
      expect(hasEnabledState(node), isTrue);
      expect(isEnabledNode(node), enabled, reason: label);
    }
    semantics.dispose();
  });

  testWidgets('a tap flips only enabled switches', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, controlsRoute);
    SemanticsNode node(String label) => t.getSemantics(find.bySemanticsLabel('$label switch'));
    await tapVisible(t, find.bySemanticsLabel('Off switch'));
    await t.pumpAndSettle();
    expect(isOn(node('Off')), isTrue);
    await tapVisible(t, find.bySemanticsLabel('Disabled off switch'));
    await t.pumpAndSettle();
    expect(isOn(node('Disabled off')), isFalse);
    semantics.dispose();
  });

  testWidgets('a switch row takes the whole touch', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, controlsRoute);
    final row = find.ancestor(of: find.text('Wi-Fi'), matching: find.byType(SwitchRow)).first;
    expect(isOn(t.getSemantics(row)), isTrue);
    await tapVisible(t, find.text('Wi-Fi'));
    await t.pumpAndSettle();
    expect(isOn(t.getSemantics(row)), isFalse);
    semantics.dispose();
  });

  testWidgets('a disabled switch fades to 0.45', (t) async {
    await startWithRoute(t, controlsRoute);
    final faded = find.descendant(of: find.bySemanticsLabel('Disabled on switch'), matching: find.byType(Opacity));
    expect(t.widget<Opacity>(faded.first).opacity, SwitchTokens.disabledOpacity);
  });

  testWidgets('chips choose one of four', (t) async {
    await startWithRoute(t, controlsRoute);
    final all = find.widgetWithText(FilterChip, 'All');
    expect(t.widget<FilterChip>(all).selected, isTrue);
    await tapVisible(t, find.widgetWithText(FilterChip, 'Starred'));
    await t.pump();
    expect(t.widget<FilterChip>(find.widgetWithText(FilterChip, 'Starred')).selected, isTrue);
    expect(t.widget<FilterChip>(all).selected, isFalse);
    expect(t.widget<FilterChip>(find.widgetWithText(FilterChip, 'Disabled')).onSelected, isNull);
  });

  testWidgets('search is 44 dp and clears text', (t) async {
    await startWithRoute(t, controlsRoute);
    final fields = find.byType(SoftSearchField);
    expect(fields, findsNWidgets(3));
    for (final e in fields.evaluate()) {
      final box = find.descendant(of: find.byElementPredicate((x) => x == e), matching: find.byType(TextField));
      expect(t.getSize(box).height, SearchTokens.height);
    }
    // "Row 4" shows the clear button; the empty one does not.
    expect(find.byTooltip('Clear search'), findsOneWidget);
    await tapVisible(t, find.byTooltip('Clear search'));
    await t.pump();
    expect(find.byTooltip('Clear search'), findsNothing);
    expect(find.text('Row 4'), findsNothing);
    await t.ensureVisible(find.byType(TextField).first);
    await t.enterText(find.byType(TextField).first, 'abc');
    await t.pump();
    expect(find.byTooltip('Clear search'), findsOneWidget);
    // The disabled field takes no text.
    expect(t.widget<TextField>(find.descendant(of: fields.last, matching: find.byType(TextField))).enabled, isFalse);
  });

  testWidgets('avatars are 40 dp and select', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(t.getSize(find.byType(Avatar).first), const Size(ListTokens.avatarSize, ListTokens.avatarSize));
    final before = checks().evaluate().length;
    await tapVisible(t, find.text('Ana Brown'));
    await t.pump();
    expect(find.text('AB'), findsNothing);
    // The row's own check and the avatar's, both drawn once chosen.
    expect(checks().evaluate().length, greaterThan(before));
  });

  testWidgets('the Rest row counts its taps', (t) async {
    await startWithRoute(t, controlsRoute);
    final row = find.widgetWithText(ListTile, 'Rest');
    await t.ensureVisible(row);
    await t.pumpAndSettle();
    expect(find.descendant(of: row, matching: find.text('0')), findsOneWidget);
    await t.tap(row);
    await t.tap(row);
    await t.pump();
    expect(find.descendant(of: row, matching: find.text('2')), findsOneWidget);
  });

  testWidgets('disabled and plain rows take no tap', (t) async {
    await startWithRoute(t, controlsRoute);
    ListTile tile(String title) =>
        t.widget<ListTile>(find.ancestor(of: find.text(title), matching: find.byType(ListTile)).first);
    expect(tile('Disabled').enabled, isFalse);
    expect(tile('Plain text').onTap, isNull);
    expect(tile('Selectable').onTap, isNotNull);
  });

  testWidgets('the large bar shows Display and subtitle', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(find.byType(LargeBar), findsNWidgets(2));
    final title = t.widget<Text>(find.text('Gallery').first);
    expect(title.style?.fontSize ?? DefaultTextStyle.of(t.element(find.text('Gallery').first)).style.fontSize, AppType.display.size);
    // The large bar builds its title twice, expanded and collapsed.
    expect(find.text('9 pages and 2 plugins'), findsWidgets);
    final withButtons = find.byType(LargeBar).last;
    expect(find.descendant(of: withButtons, matching: find.byTooltip('Search')), findsOneWidget);
    expect(find.byTooltip('More'), findsOneWidget);
  });

  testWidgets('the standard bar shows a subtitle and two buttons', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(find.byType(StandardBar), findsNWidgets(2));
    final withButtons = find.byType(StandardBar).last;
    expect(find.descendant(of: withButtons, matching: find.text('Inbox')), findsOneWidget);
    expect(find.descendant(of: withButtons, matching: find.text('3 unread')), findsOneWidget);
    expect(find.descendant(of: withButtons, matching: find.byTooltip('Search')), findsOneWidget);
    expect(find.descendant(of: withButtons, matching: find.byTooltip('Refresh')), findsOneWidget);
  });

  testWidgets('the four bar buttons count in one line', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(find.text('Bar buttons tapped: 0'), findsOneWidget);
    // Two buttons are named Search, one on each bar with buttons.
    expect(find.byTooltip('Search'), findsNWidgets(2));
    for (final button in [
      find.byTooltip('Search').first,
      find.byTooltip('Refresh'),
      find.byTooltip('Search').last,
      find.byTooltip('More'),
    ]) {
      await tapVisible(t, button);
      await t.pump();
    }
    expect(find.text('Bar buttons tapped: 4'), findsOneWidget);
  });

  testWidgets('the tab bar card counts, hides and shows', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(find.byType(NavigationBar), findsOneWidget);
    expect(t.getSize(find.byType(NavigationBar)).height, TabBarTokens.height);
    expect(find.text('Open tab: 1'), findsOneWidget);
    await tapVisible(t, find.descendant(of: find.byType(NavigationBar), matching: find.text('Fields')));
    await t.pump();
    expect(find.text('Open tab: 3'), findsOneWidget);
    await tapVisible(t, find.text('Hide or show the bar'));
    await t.pump();
    expect(find.byType(NavigationBar), findsNothing);
    await tapVisible(t, find.text('Hide or show the bar'));
    await t.pump();
    expect(t.widget<NavigationBar>(find.byType(NavigationBar)).selectedIndex, 2);
  });

  testWidgets('the tokens card shows Display and Number type', (t) async {
    await startWithRoute(t, controlsRoute);
    expect(t.widget<Text>(find.text("Display, a page's title")).style?.fontSize, AppType.display.size);
    expect(t.widget<Text>(find.text('1,284')).style?.fontSize, AppType.number.size);
    expect(t.widget<Text>(find.text('1,284')).style?.fontWeight, FontWeight.w600);
  });
}
