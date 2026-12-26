import 'package:material_ui/material_ui.dart' show ThemeMode;

import 'list_model.dart';
import 'lucide.dart';

/// One row of the Pages section: the gallery's `Page` table (lib.rs) read by the Home and the
/// Pages tab. test/home_pages_test.dart reads lib.rs and fails when a row differs.
class PageRow {
  const PageRow(this.title, this.subtitle, this.icon, [this.value]);

  final String title;
  final String subtitle;
  final IconPaths icon;

  /// The figure at the end of the row: the List's rows and the plugins.
  final String? value;
}

abstract final class PageTable {
  /// How many plugins the Plugins row counts (`PLUGIN_COUNT`).
  static const int pluginCount = 2;

  /// The twelve pages, in the order of `Page::ALL`.
  static const rows = [
    PageRow('List', '10,000 rows', Lucide.list, itemsLabel),
    PageRow('Lists', 'Mixed rows, grids, sections', Lucide.layoutGrid),
    PageRow('Gestures', 'Tap, drag, fling', Lucide.hand),
    PageRow('Motion', 'Springs and tweens', Lucide.audioWaveform),
    PageRow('Text', 'Shaping and wrapping', Lucide.type),
    PageRow('Fields', 'Input and secrets', Lucide.textCursorInput),
    PageRow('Plugins', 'Demo and live updates', Lucide.plug, '$pluginCount'),
    PageRow('Drawing', 'Canvas, charts and icons', Lucide.pencil),
    PageRow('Widgets', 'Controls and dialogs', Lucide.layers),
    PageRow('Lab', "The renderer's scene set", Lucide.flaskConical),
    PageRow('Desktop', 'Menus, tooltips, shortcuts', Lucide.menu),
    PageRow('Images', 'Photos, avatars, illustrations', Lucide.image),
  ];

  /// The line under Home's title.
  static String get subtitleLine => '${rows.length} pages and $pluginCount plugins';

  /// The theme choices in the order the segmented control shows them, with the mode each sets.
  static const themeChoices = [
    ('System', ThemeMode.system),
    ('Light', ThemeMode.light),
    ('Dark', ThemeMode.dark),
  ];
}
