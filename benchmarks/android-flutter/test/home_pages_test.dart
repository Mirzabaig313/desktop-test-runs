import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/lucide.dart';
import 'package:fluttertwin/lucide_icon.dart';
import 'package:fluttertwin/page_table.dart';
import 'package:fluttertwin/shell_model.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app_harness.dart';
import 'support/framework_source.dart';

/// The Home and Pages tables against the gallery's sources (`lib.rs`, `home.rs`), and the two
/// pages that show them.
void main() {
  final lib = readFramework('crates/framebind-gallery/src/lib.rs');
  final home = readFramework('crates/framebind-gallery/src/home.rs');

  /// The `Page::X => ...` arms of `fn name(self)` in lib.rs, by variant.
  Map<String, String> arms(String name, RegExp arm) {
    final start = lib.indexOf('fn $name(self)');
    final end = lib.indexOf('\n    }\n', start);
    return {for (final m in arm.allMatches(lib.substring(start, end))) m.group(1)!: m.group(2)!};
  }

  final order = [
    for (final m in RegExp(r'Page::(\w+),').allMatches(lib.substring(
      lib.indexOf('const ALL: [Page; 12]'),
      lib.indexOf('];', lib.indexOf('const ALL: [Page; 12]')),
    )))
      m.group(1)!,
  ];

  test('the page titles and subtitles are the gallerys', () {
    final titles = arms('title', RegExp(r'Page::(\w+) => "([^"]*)"'));
    final subtitles = arms('subtitle', RegExp(r'Page::(\w+) => "([^"]*)"'));
    expect(order, hasLength(12));
    expect([for (final p in PageTable.rows) p.title], [for (final v in order) titles[v]]);
    expect([for (final p in PageTable.rows) p.subtitle], [for (final v in order) subtitles[v]]);
  });

  test('each page has the gallerys icon', () {
    final icons = arms('icon', RegExp(r'Page::(\w+) => icons::(\w+)'));
    expect(
      [for (final p in PageTable.rows) p.icon.name],
      [for (final v in order) icons[v]!.toLowerCase().replaceAll('_', '-')],
    );
  });

  test('the figures are the gallerys', () {
    final start = lib.indexOf('fn count(self)');
    final body = lib.substring(start, lib.indexOf('\n    }\n', start));
    expect(body, contains('Page::List => Some(list::ITEMS_LABEL.to_owned())'));
    expect(body, contains('Page::Plugins => Some(plugins::PLUGIN_COUNT.to_string())'));
    final values = {for (final p in PageTable.rows) p.title: p.value};
    expect(values, {
      for (final p in PageTable.rows) p.title: switch (p.title) { 'List' => '10,000', 'Plugins' => '2', _ => null },
    });
  });

  test('the subtitle counts the pages and plugins', () {
    final plugins = readFramework('crates/framebind-gallery/src/plugins/mod.rs');
    final names = RegExp(r'const PLUGIN_NAMES: \[&str; (\d+)\]').firstMatch(plugins)!;
    expect(PageTable.pluginCount, int.parse(names.group(1)!));
    expect(home, contains('"{} pages and {PLUGIN_COUNT} plugins"'));
    expect(PageTable.subtitleLine, '12 pages and 2 plugins');
  });

  test('the theme choices are the gallerys', () {
    final modes = [
      for (final m in RegExp(r'\(ThemeMode::(\w+), "(\w+)"\)').allMatches(home)) m.group(2)!,
    ];
    expect(PageTable.themeChoices.map((c) => c.$1), modes);
  });

  testWidgets('Home reads in the mock-ups order', (t) async {
    await startWithRoute(t, '/');
    String? above;
    for (final text in ['Gallery', '12 pages and 2 plugins', 'Counter', 'Theme', 'Reduce motion', 'Pages']) {
      final top = t.getTopLeft(find.text(text).first).dy;
      if (above != null) expect(top, greaterThan(t.getTopLeft(find.text(above).first).dy), reason: text);
      above = text;
    }
    expect(find.text('Widget gallery'), findsNothing);
    expect(find.text('Add one'), findsOneWidget);
    expect(find.text('Reset'), findsOneWidget);
    for (final p in ['System', 'Light', 'Dark']) {
      expect(find.text(p), findsOneWidget);
    }
    expect(find.text('Shorter, simpler transitions'), findsOneWidget);
    expect(find.text('A signal, no rebuild'), findsOneWidget);
  });

  testWidgets('Home lists the twelve pages as one section', (t) async {
    await startWithRoute(t, '/');
    await t.ensureVisible(find.widgetWithText(ListTile, 'Images'));
    await t.pumpAndSettle();
    for (final p in PageTable.rows) {
      expect(find.text(p.title), findsWidgets, reason: p.title);
      expect(find.text(p.subtitle), findsOneWidget, reason: p.subtitle);
    }
    expect(find.text('12'), findsOneWidget);
    expect(find.text('10,000'), findsOneWidget);
    expect(find.byType(ListTile), findsNWidgets(12));
  });

  testWidgets('the List row is one node named List', (t) async {
    final semantics = t.ensureSemantics();
    await startWithRoute(t, '/');
    final row = t.getSemantics(find.widgetWithText(ListTile, 'List').first);
    // compare.sh matches content-desc exactly, and Android joins label, value and hint.
    expect((row.label, row.value, row.hint), ('List', '', ''));
    semantics.dispose();
  });

  testWidgets('the counter counts and survives tabs', (t) async {
    await startWithRoute(t, '/');
    expect(counter(0), findsOneWidget);
    await t.tap(find.text('Add one'));
    await t.tap(find.text('Add one'));
    await t.pump();
    expect(counter(2), findsOneWidget);
    await t.tap(find.text('Pages').last);
    await t.pumpAndSettle();
    await t.tap(find.text('Home').last);
    await t.pumpAndSettle();
    expect(counter(2), findsOneWidget);
    await t.tap(find.text('Reset'));
    await t.pump();
    expect(counter(0), findsOneWidget);
  });

  testWidgets('the theme control writes the mode', (t) async {
    await startWithRoute(t, '/');
    BuildContext context() => t.element(find.text('Counter'));
    await t.tap(find.text('Dark'));
    await t.pumpAndSettle();
    expect(Theme.of(context()).brightness, Brightness.dark);
    await t.tap(find.text('Light'));
    await t.pumpAndSettle();
    expect(Theme.of(context()).brightness, Brightness.light);
  });

  testWidgets('the reduce motion row switches the apps animations', (t) async {
    await startWithRoute(t, '/');
    BuildContext context() => t.element(find.text('Counter'));
    expect(MediaQuery.disableAnimationsOf(context()), isFalse);
    await t.tap(find.text('Reduce motion'));
    await t.pumpAndSettle();
    expect(MediaQuery.disableAnimationsOf(context()), isTrue);
    await t.tap(find.text('Reduce motion'));
    await t.pumpAndSettle();
    expect(MediaQuery.disableAnimationsOf(context()), isFalse);
  });

  testWidgets('a page row has tile and chevron', (t) async {
    await startWithRoute(t, '/');
    final row = find.widgetWithText(ListTile, 'List').first;
    expect(find.descendant(of: row, matching: find.byType(LucideIcon)), findsNWidgets(2));
    final icons = t.widgetList<LucideIcon>(find.descendant(of: row, matching: find.byType(LucideIcon)));
    expect(icons.map((i) => i.icon), [Lucide.list, Lucide.chevronRight]);
  });

  testWidgets('the Pages tab: large title, eleven rows', (t) async {
    await startWithRoute(t, '/');
    await t.tap(find.text('Pages').last);
    await t.pumpAndSettle();
    expect(find.text('Gallery'), findsNothing);
    expect(largeBar('Pages'), findsOneWidget);
    for (final p in PageTable.rows) {
      expect(find.text(p.title), findsWidgets, reason: p.title);
    }
    expect(find.text('Add one'), findsNothing);
    expect(AppTab.pages.label, 'Pages');
  });
}
