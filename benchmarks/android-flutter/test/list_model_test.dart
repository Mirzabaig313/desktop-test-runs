import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/list_model.dart';

import 'support/framework_source.dart';

/// The List page's model against the gallery's: the shared vectors (`VECTORS` in
/// `crates/framebind-gallery/src/tests/list_data.rs`, read from that file) and the rules of
/// `list_data.rs`.
void main() {
  final vectorSource = readFramework('crates/framebind-gallery/src/tests/list_data.rs');

  /// Every `vector(id, (title, subtitle), (initials, time), (starred, archived), section)`.
  List<List<String>> vectors() {
    final table = vectorSource.substring(vectorSource.indexOf('const VECTORS'));
    final rows = RegExp(
      r'vector\(\s*(\d+),\s*\("([^"]*)", "([^"]*)"\),\s*\("([^"]*)", "([^"]*)"\),\s*\((true|false), (true|false)\),\s*"([^"]*)",\s*\)',
    ).allMatches(table.substring(0, table.indexOf('];')));
    return [for (final m in rows) [for (var i = 1; i <= 8; i++) m.group(i)!]];
  }

  test('the vector table is read whole', () {
    final declared = RegExp(r'const VECTORS: \[Vector; (\d+)\]').firstMatch(vectorSource)!;
    expect(vectors(), hasLength(int.parse(declared.group(1)!)));
  });

  test('fixtures are the gallerys vectors', () {
    for (final [id, title, subtitle, initials, time, starred, archived, section] in vectors()) {
      final n = int.parse(id);
      expect(rowTitle(n), title, reason: 'title of $n');
      expect(rowSubtitle(n), subtitle, reason: 'subtitle of $n');
      expect(rowInitials(n), initials, reason: 'initials of $n');
      expect(rowTime(n), time, reason: 'time of $n');
      expect(isStarred(n), starred == 'true', reason: 'starred $n');
      expect(isArchived(n), archived == 'true', reason: 'archived $n');
      expect(timeSection(n).label, section, reason: 'section of $n');
    }
  });

  test('time sections follow the fixtures', () {
    final sections = [for (var n = 1; n <= itemCount; n++) timeSection(n)];
    for (var i = 1; i < sections.length; i++) {
      expect(sections[i].index, greaterThanOrEqualTo(sections[i - 1].index));
    }
    int count(TimeSection s) => sections.where((x) => x == s).length;
    expect(count(TimeSection.today), 9);
    expect(count(TimeSection.earlierToday), 75);
    expect(count(TimeSection.yesterday), 205);
    expect(count(TimeSection.older), 10000 - 84 - 205);
    expect([for (var n = 1; n <= itemCount; n++) if (isToday(n)) n], hasLength(84));
  });

  test('matching ids agree with formatting', () {
    const deleted = [3, 12, 120];
    for (final filter in Filter.values) {
      for (final query in ['', '1', '12', 'row 1', '00', '9999', 'x', 'row 10000']) {
        final want = [
          for (var n = 1; n <= itemCount; n++)
            if (!deleted.contains(n) &&
                switch (filter) {
                  Filter.all => true,
                  Filter.today => isToday(n),
                  Filter.starred => n % 3 == 0,
                  Filter.archived => n % 5 == 0,
                } &&
                'row $n'.contains(query))
              n,
        ];
        expect(matchingIds(filter, query, deleted), want, reason: '$filter "$query"');
      }
    }
  });

  test('the filter labels are the gallerys chips', () {
    final source = readFramework('crates/framebind-gallery/src/list_data.rs');
    final labels = [
      for (final m in RegExp(r'Filter::\w+ => "(\w+)",').allMatches(source)) m.group(1)!,
    ];
    expect([for (final f in Filter.values) f.label], labels);
    expect(itemsLabel, '10,000');
    expect(source, contains('pub(crate) const ITEMS_LABEL: &str = "$itemsLabel";'));
  });

  test('delete and restore keep the order', () {
    final m = ListModel();
    expect((m.visibleLength, m.visibleAt(2)), (10000, 3));
    m.delete(3);
    m.delete(1);
    m.delete(3);
    expect(m.deletedCount, 2);
    expect((m.visibleLength, m.visibleAt(0), m.visibleAt(1)), (9998, 2, 4));
    m.restore(3);
    expect(m.visibleAt(1), 3);
    m.restore(3);
    expect(m.visibleLength, 9999);
    expect(m.isDeleted(1), isTrue);
    expect(m.isDeleted(3), isFalse);
    expect(m.delete(0), isFalse);
    expect(m.delete(10001), isFalse);
  });

  test('filter and search leave the rows they match', () {
    final m = ListModel();
    m.chooseFilter(2);
    expect((m.filter, m.visibleAt(0)), (Filter.starred, 3));
    m.chooseFilter(9);
    expect(m.filter, Filter.starred);
    m.setQuery('  ROW 1 ');
    expect(m.query, 'row 1');
    expect(m.visibleAt(0), 12);
    m.delete(12);
    expect(m.visibleAt(0), 15);
    m.setQuery('');
    m.chooseFilter(0);
    expect(m.visibleLength, 9999);
  });

  test('selection toggles and a delete clears its row', () {
    final m = ListModel();
    expect(m.selecting, isFalse);
    m.select(5);
    m.select(5);
    m.toggle(6);
    expect((m.selectedCount, m.isSelected(5), m.isSelected(7)), (2, true, false));
    m.toggle(5);
    expect(m.selectedCount, 1);
    m.delete(6);
    expect(m.selecting, isFalse);
    m.select(7);
    m.delete(8);
    m.select(8);
    expect(m.isSelected(8), isFalse);
    m.clearSelection();
    expect(m.selecting, isFalse);
  });

  test('the model tells its listeners of each change', () {
    final m = ListModel();
    var calls = 0;
    m.addListener(() => calls++);
    m.delete(2);
    m.restore(2);
    m.toggle(4);
    m.clearSelection();
    m.chooseFilter(1);
    m.setQuery('9');
    expect(calls, 6);
    // No change, no call.
    m.chooseFilter(1);
    m.setQuery('9');
    m.restore(77);
    expect(calls, 6);
  });
}
