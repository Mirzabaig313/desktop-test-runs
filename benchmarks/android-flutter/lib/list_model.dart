import 'package:flutter/foundation.dart';

// The List page's data and state, as the gallery's list_data.rs has them. The 10,000 rows are not
// stored: a row is its number, and everything the page shows about it is a pure function of that
// number. Nothing reads the clock. test/list_model_test.dart reads the gallery's vector table
// (tests/list_data.rs) and fails when a value differs.

/// How many rows the list starts with, and the figure the rows and the Home row write.
const int itemCount = 10000;
const String itemsLabel = '10,000';

/// How many minutes older each row is than the one above it, the first row's time (09:41, in
/// minutes after midnight) and the length of a day.
const int _stepMinutes = 7;
const int _firstRowMinutes = 9 * 60 + 41;
const int _dayMinutes = 24 * 60;

/// How far back the section "Today" goes, in minutes.
const int _todayWindowMinutes = 60;

/// Every third row is starred, every fifth archived.
const int _starredEvery = 3;
const int _archivedEvery = 5;

const String _letters = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ';

/// How far the second initial is from the first in the alphabet.
const int _initialShift = 11;

/// What the filter chips choose, in the order the chips show them.
enum Filter {
  all('All'),
  today('Today'),
  starred('Starred'),
  archived('Archived');

  const Filter(this.label);

  final String label;

  /// Whether row [id] is one this filter keeps.
  bool keeps(int id) => switch (this) {
    Filter.all => true,
    Filter.today => isToday(id),
    Filter.starred => isStarred(id),
    Filter.archived => isArchived(id),
  };
}

/// The group a row's time falls in; they go back in time as the row's number grows.
enum TimeSection {
  today('Today'),
  earlierToday('Earlier today'),
  yesterday('Yesterday'),
  older('Older');

  const TimeSection(this.label);

  final String label;
}

String rowTitle(int id) => 'Row $id';

String rowSubtitle(int id) => 'Item $id of $itemsLabel';

/// Two letters from the number: the first walks the alphabet, the second is 11 letters on.
String rowInitials(int id) {
  final first = (id - 1).clamp(0, itemCount) % _letters.length;
  return _letters[first] + _letters[(first + _initialShift) % _letters.length];
}

/// How many minutes before the first row's time row [id] is.
int _ageMinutes(int id) => (id - 1) * _stepMinutes;

/// How many days before the first row's day row [id] is: 0 for the first day.
int _day(int id) {
  final age = _ageMinutes(id);
  if (age <= _firstRowMinutes) return 0;
  return 1 + (age - _firstRowMinutes - 1) ~/ _dayMinutes;
}

/// The time shown at the end of the row: the clock on the first day, then "Yesterday" and
/// "N days ago".
String rowTime(int id) {
  switch (_day(id)) {
    case 0:
      final minutes = _firstRowMinutes - _ageMinutes(id);
      String two(int n) => n.toString().padLeft(2, '0');
      return '${two(minutes ~/ 60)}:${two(minutes % 60)}';
    case 1:
      return 'Yesterday';
    case final days:
      return '$days days ago';
  }
}

/// Whether row [id] falls on the first day, which is what the chip "Today" keeps.
bool isToday(int id) => _day(id) == 0;

bool isStarred(int id) => id % _starredEvery == 0;

bool isArchived(int id) => id % _archivedEvery == 0;

TimeSection timeSection(int id) => switch (_day(id)) {
  0 when _ageMinutes(id) < _todayWindowMinutes => TimeSection.today,
  0 => TimeSection.earlierToday,
  1 => TimeSection.yesterday,
  _ => TimeSection.older,
};

/// The numbers of the rows that [filter] keeps and whose title holds [query] (lower case), less
/// the numbers in [deleted] (sorted), in the order of the list.
List<int> matchingIds(Filter filter, String query, List<int> deleted) => [
  for (var id = 1; id <= itemCount; id++)
    if (filter.keeps(id) && 'row $id'.contains(query) && _binarySearch(deleted, id) < 0) id,
];

/// The index of [id] in the sorted [ids], or -1.
int _binarySearch(List<int> ids, int id) {
  var low = 0, high = ids.length - 1;
  while (low <= high) {
    final mid = (low + high) >> 1;
    if (ids[mid] == id) return mid;
    if (ids[mid] < id) {
      low = mid + 1;
    } else {
      high = mid - 1;
    }
  }
  return -1;
}

/// What changes on the List page: the chosen filter, the search text (trimmed, lower case), the
/// deleted rows and the selected rows. The rows the filter and the search leave are worked out
/// when one of them or the deletes change, not when a row is read, so a row's place is its place
/// among them and an undo puts a row back where its number belongs.
class ListModel extends ChangeNotifier {
  ListModel() : _visible = matchingIds(Filter.all, '', const []);

  int _filter = 0;
  String _query = '';
  final List<int> _deleted = [];
  final List<int> _selected = [];
  List<int> _visible;

  /// The chosen filter.
  Filter get filter => Filter.values[_filter];

  /// The search text as the model keeps it: trimmed and lower case.
  String get query => _query;

  int get visibleLength => _visible.length;

  /// The number of the [index]th row the filter and the search leave, or null past the end.
  int? visibleAt(int index) => index >= 0 && index < _visible.length ? _visible[index] : null;

  /// The place of row [id] among the visible rows, or -1.
  int visibleIndexOf(int id) => _binarySearch(_visible, id);

  int get deletedCount => _deleted.length;

  int get selectedCount => _selected.length;

  /// Whether any row is selected: a tap toggles a row while this is true.
  bool get selecting => _selected.isNotEmpty;

  bool isDeleted(int id) => _binarySearch(_deleted, id) >= 0;

  bool isSelected(int id) => _selected.contains(id);

  /// Chooses the filter at [index]; an index past the end changes nothing.
  void chooseFilter(int index) {
    if (index < 0 || index >= Filter.values.length || index == _filter) return;
    _filter = index;
    _refresh();
  }

  /// Searches for [text], trimmed and in lower case.
  void setQuery(String text) {
    final wanted = text.trim().toLowerCase();
    if (wanted == _query) return;
    _query = wanted;
    _refresh();
  }

  /// Deletes row [id] and takes it out of the selection. False when it was deleted already or
  /// is no row.
  bool delete(int id) {
    if (id < 1 || id > itemCount || isDeleted(id)) return false;
    final at = _deleted.indexWhere((n) => n > id);
    _deleted.insert(at < 0 ? _deleted.length : at, id);
    _selected.remove(id);
    _refresh();
    return true;
  }

  /// Puts a deleted row back: it returns to its place, since the order is the numbers'.
  void restore(int id) {
    if (!_deleted.remove(id)) return;
    _refresh();
  }

  /// Selects row [id] if it is a row that has not been deleted; it stays selected if it was.
  void select(int id) {
    if (id < 1 || id > itemCount || isDeleted(id) || isSelected(id)) return;
    _selected.add(id);
    notifyListeners();
  }

  /// Selects row [id], or takes it out of the selection when it is in it.
  void toggle(int id) {
    if (_selected.remove(id)) {
      notifyListeners();
    } else {
      select(id);
    }
  }

  void clearSelection() {
    if (_selected.isEmpty) return;
    _selected.clear();
    notifyListeners();
  }

  void _refresh() {
    _visible = matchingIds(filter, _query, _deleted);
    notifyListeners();
  }
}
