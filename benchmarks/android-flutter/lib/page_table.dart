import 'package:material_ui/material_ui.dart' show ThemeMode;

import 'list_model.dart';
import 'lucide.dart';

class PageRow {
  const PageRow(this.title, this.subtitle, this.icon, [this.value]);

  final String title;
  final String subtitle;
  final IconPaths icon;

  final String? value;
}

abstract final class PageTable {
  static const int pluginCount = 7;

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

  static String get subtitleLine => '${rows.length} pages and $pluginCount plugins';

  static const themeChoices = [
    ('System', ThemeMode.system),
    ('Light', ThemeMode.light),
    ('Dark', ThemeMode.dark),
  ];
}
