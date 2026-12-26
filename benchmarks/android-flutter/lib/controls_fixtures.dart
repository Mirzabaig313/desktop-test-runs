import 'lucide.dart';

/// The Controls page's cards and the texts they show, as the gallery's Controls section has them
/// (crates/framebind-gallery/src/control_states/). test/controls_fixtures_test.dart reads those
/// files and fails when a header, a text, a filter, a tab or the card order differs.
abstract final class ControlsFixtures {
  static const filters = ['All', 'Today', 'Starred', 'Archived'];

  /// The switch card's four switches: label, on at the start, enabled.
  static const switchStates = [
    ('Off', false, true),
    ('On', true, true),
    ('Disabled off', false, false),
    ('Disabled on', true, false),
  ];

  /// The tab bar card's tabs: label and icon, as `tab_bar/mod.rs` builds them.
  static const tabBarTabs = [
    ('Home', Lucide.house),
    ('Pages', Lucide.layoutGrid),
    ('Fields', Lucide.textCursorInput),
    ('Lab', Lucide.flaskConical),
  ];

  static const tokensTitle = 'New tokens';
  static const tokensStatus = 'type and colour roles';
  static const displayText = "Display, a page's title";
  static const numberFigure = '1,284';
  static const numberText = 'Number, a large figure';
  static const iconText = 'Icon, then faint text';

  /// The top bar card's line: the taps on its four bar buttons.
  static String topBarTapsText(int taps) => 'Bar buttons tapped: $taps';

  /// The tab bar card's line, which counts from one.
  static String openTabText(int selected) => 'Open tab: ${selected + 1}';

  static const cards = [
    ControlsCard('tokens.rs', tokensTitle, tokensStatus, [
      displayText, numberFigure, numberText, 'Blue tile', 'Orange tile', 'Purple tile',
      'Indigo tile', 'Green tile', 'Selected', 'Strong tint', 'Pressed', 'Chip on', 'Switch on',
      'Switch off', iconText,
    ]),
    ControlsCard('top_bar/mod.rs', 'Top bar', 'standard and large', [
      'Standard', 'Details', 'Standard, a subtitle and two buttons', 'Inbox', '3 unread',
      'Refresh', 'Large title', 'Gallery', 'Large title, a subtitle and two buttons',
      '9 pages and 2 plugins', 'Search', 'More',
    ]),
    ControlsCard('switch/mod.rs', 'Switch', 'tap it, or Tab and Space', [
      'Off', 'On', 'Disabled off', 'Disabled on', 'Reduce motion',
      'Shorter, simpler transitions', 'Wi-Fi', 'A press widens the knob; Tab shows the focus ring.',
    ]),
    ControlsCard('chip/mod.rs', 'Chips', 'one choice of four', [
      'Filter', 'Rest, chosen, with an icon, disabled', 'Rest', 'Chosen', 'Favourites', 'Disabled',
      'All', 'Today', 'Starred', 'Archived',
    ]),
    ControlsCard('avatar/mod.rs', 'Avatar', 'tap the first row', [
      'People', 'Ana Brown', 'Tap to select', 'AB', 'Ben Cole', 'At rest', 'BC', 'Cy Diaz',
      'Always selected', 'CD', 'DE', 'Dana Evans, selected',
      'A labelled avatar is an image for a screen reader.',
    ]),
    ControlsCard('grouped_list/mod.rs', 'Grouped list', 'tap a row, or Tab and Enter', [
      'States', 'Rest', 'Tile, subtitle, value, chevron', 'Selectable', 'A tap chooses it',
      'Plain text', 'No tap, no focus stop', 'Disabled', 'Faint text, no tap', '4', 'With a switch',
      'Reduce motion', 'Shorter, simpler transitions', 'Theme', 'System',
      'A press fills the row; Tab shows the focus ring.',
    ]),
    ControlsCard('search_field/mod.rs', 'Search field', 'empty, with text, disabled', [
      'Empty', 'Search rows', 'Search 10,000 rows', 'With text, the clear button shows', 'Row 4',
      'Search again', 'Disabled', 'Search off', 'Search is off',
    ]),
    ControlsCard('tab_bar/mod.rs', 'Tab bar', 'four tabs', [
      'Home', 'Pages', 'Fields', 'Lab', 'Hidden while the keyboard is up',
      'Hide or show the bar',
    ]),
  ];
}

/// A card: its gallery file, its header's title and status, and the texts it shows.
class ControlsCard {
  const ControlsCard(this.file, this.title, this.status, this.texts);

  final String file;
  final String title;
  final String status;
  final List<String> texts;
}
