import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/control_tokens.dart';
import 'package:fluttertwin/grouped_list.dart';
import 'package:fluttertwin/large_bar.dart';
import 'package:fluttertwin/soft_chip.dart';
import 'package:fluttertwin/theme.dart';
import 'package:material_ui/material_ui.dart';

/// The sizes Material's parts take under Soft's settings, in a window wide enough that no text
/// wraps (the test font is as wide as it is tall, so a card's captions would).
void main() {
  Future<void> pumpWide(WidgetTester t, Widget child) async {
    t.view.physicalSize = const Size(6000, 3000);
    t.view.devicePixelRatio = 3;
    addTearDown(t.view.reset);
    await t.pumpWidget(
      MaterialApp(
        theme: appTheme(Brightness.light),
        home: Scaffold(body: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [child])),
      ),
    );
  }

  testWidgets('rows are 56 dp, or 68 with subtitle', (t) async {
    await pumpWide(
      t,
      const Column(
        children: [
          SoftRow(RowSpec('One line')),
          SoftRow(RowSpec('Two lines', subtitle: 'A subtitle')),
        ],
      ),
    );
    expect(t.getSize(find.widgetWithText(ListTile, 'One line')).height, ListTokens.oneLineHeight);
    expect(t.getSize(find.widgetWithText(ListTile, 'Two lines')).height, ListTokens.twoLineHeight);
  });

  testWidgets('a row text starts where the separator starts', (t) async {
    await pumpWide(
      t,
      const Column(
        children: [
          SoftRow(RowSpec('Plain', subtitle: 's')),
          SoftRow(RowSpec('Tile', subtitle: 's', leading: Leading.tile, leadingWidget: SizedBox(width: 32, height: 32))),
          SoftRow(RowSpec('Avatar', subtitle: 's', leading: Leading.avatar, leadingWidget: SizedBox(width: 40, height: 40))),
        ],
      ),
    );
    for (final (title, leading) in [('Plain', Leading.none), ('Tile', Leading.tile), ('Avatar', Leading.avatar)]) {
      expect(t.getTopLeft(find.text(title)).dx, separatorStart(leading), reason: title);
    }
  });

  testWidgets('a chip is 32 dp in 48 dp', (t) async {
    await pumpWide(t, SoftChip('Chip', selected: false, onTap: () {}));
    final chip = find.widgetWithText(FilterChip, 'Chip');
    expect(t.getSize(chip).height, 48);
    final body = find.descendant(of: chip, matching: find.byType(Material)).first;
    expect(t.getSize(body).height, ChipTokens.height);
  });

  testWidgets('a chip keeps 12 dp beside its label', (t) async {
    await pumpWide(t, SoftChip('Chip', selected: false, onTap: () {}));
    final chip = find.widgetWithText(FilterChip, 'Chip');
    final body = find.descendant(of: chip, matching: find.byType(Material)).first;
    final label = t.getRect(find.text('Chip'));
    expect(label.left - t.getRect(body).left, ChipTokens.padding);
    expect(t.getRect(body).right - label.right, ChipTokens.padding);
  });

  testWidgets('the large bar is 152 dp tall', (t) async {
    await pumpWide(t, const SizedBox(width: 300, child: LargeBar('Gallery')));
    expect(t.getSize(find.byType(LargeBar)).height, LargeBar.height);
    // Material insets the title 16 dp where Soft's is 20.
    expect(t.getTopLeft(find.text('Gallery').first).dx, 16);
  });

  testWidgets('the theme control is 48 dp tall', (t) async {
    await pumpWide(
      t,
      SizedBox(
        width: 300,
        child: SegmentedButton<int>(
          showSelectedIcon: false,
          segments: const [ButtonSegment(value: 0, label: Text('A')), ButtonSegment(value: 1, label: Text('B'))],
          selected: const {0},
        ),
      ),
    );
    expect(t.getSize(find.byType(SegmentedButton<int>)).height, 48);
  });
}
