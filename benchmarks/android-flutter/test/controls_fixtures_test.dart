import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/controls_fixtures.dart';
import 'package:fluttertwin/lucide.dart';

import 'support/framework_source.dart';

/// The Controls page's cards and texts against the gallery's Controls section
/// (`control_states/`): the same cards in the same order, with the same headers and texts.
void main() {
  String gallery(String file) => readFramework('crates/framebind-gallery/src/control_states/$file');

  test('the cards are the gallerys in its order', () {
    final section = gallery('mod.rs');
    final body = section.substring(section.indexOf('column(('), section.indexOf('))\n    .gap'));
    // `tokens::tokens_card(),` and `top_bar::top_bar_card(),` name the module first.
    final order = [for (final m in RegExp(r'(\w+)::\w+\(\)').allMatches(body)) m.group(1)!];
    final twin = [
      for (final card in ControlsFixtures.cards) card.file.split('/').first.replaceAll('.rs', ''),
    ];
    expect(twin, order);
  });

  test('each card has the gallerys header', () {
    for (final card in ControlsFixtures.cards) {
      final header = 'card_header("${card.title}", "${card.status}")';
      expect(gallery(card.file), contains(header), reason: card.file);
    }
  });

  test('each text is one the gallery card shows', () {
    for (final card in ControlsFixtures.cards) {
      final source = gallery(card.file);
      for (final text in card.texts) {
        expect(source, contains('"$text"'), reason: '${card.file}: "$text"');
      }
    }
  });

  test('the filter chips are the gallerys', () {
    final filters = RegExp(r'const FILTERS: \[&str; \d\] = \[([^\]]*)]').firstMatch(gallery('chip/mod.rs'))!;
    final names = [for (final m in RegExp(r'"([^"]*)"').allMatches(filters.group(1)!)) m.group(1)!];
    expect(ControlsFixtures.filters, names);
  });

  test('the switch states are the gallerys', () {
    final source = gallery('switch/mod.rs');
    for (final (label, on, enabled) in ControlsFixtures.switchStates) {
      expect(source, contains('state("$label", $on, $enabled)'));
    }
    expect(ControlsFixtures.switchStates, hasLength(4));
  });

  test('the tab bar has the gallerys tabs', () {
    final source = gallery('tab_bar/mod.rs');
    final tabs = [
      for (final m in RegExp(r'\.tab\("([^"]*)", \|t\| t\.icon\(icons::(\w+)\)\)').allMatches(source))
        (m.group(1)!, m.group(2)!.toLowerCase().replaceAll('_', '-')),
    ];
    expect([for (final (label, icon) in ControlsFixtures.tabBarTabs) (label, icon.name)], tabs);
    for (final (_, icon) in ControlsFixtures.tabBarTabs) {
      expect(Lucide.all, contains(icon));
    }
  });

  test('the bar buttons count in the gallerys line', () {
    expect(gallery('top_bar/mod.rs'), contains('format!("Bar buttons tapped: {}", taps.get())'));
    expect(ControlsFixtures.topBarTapsText(0), 'Bar buttons tapped: 0');
    expect(ControlsFixtures.topBarTapsText(2), 'Bar buttons tapped: 2');
  });

  test('the open tab text counts from one', () {
    expect(gallery('tab_bar/mod.rs'), contains('format!("Open tab: {}", selected.get() + 1)'));
    expect(ControlsFixtures.openTabText(0), 'Open tab: 1');
    expect(ControlsFixtures.openTabText(3), 'Open tab: 4');
  });
}
