import 'package:flutter/foundation.dart';

const int itemCount = 10000;
const String itemsLabel = '10,000';

const int _stepMinutes = 7;
const int _firstRowMinutes = 9 * 60 + 41;
const int _dayMinutes = 24 * 60;

const int _todayWindowMinutes = 60;

const int _starredEvery = 3;
const int _archivedEvery = 5;

const String _letters = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ';

const int _initialShift = 11;

enum Filter {
  all('All'),
  today('Today'),
  starred('Starred'),
  archived('Archived');

  const Filter(this.label);

  final String label;

  bool keeps(int id) => switch (this) {
    Filter.all => true,
    Filter.today => isToday(id),
    Filter.starred => isStarred(id),
    Filter.archived => isArchived(id),
  };
}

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

String rowInitials(int id) {
  final first = (id - 1).clamp(0, itemCount) % _letters.length;
  return _letters[first] + _letters[(first + _initialShift) % _letters.length];
}

int _ageMinutes(int id) => (id - 1) * _stepMinutes;

int _day(int id) {
  final age = _ageMinutes(id);
  if (age <= _firstRowMinutes) return 0;
  return 1 + (age - _firstRowMinutes - 1) ~/ _dayMinutes;
}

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

bool isToday(int id) => _day(id) == 0;

bool isStarred(int id) => id % _starredEvery == 0;

bool isArchived(int id) => id % _archivedEvery == 0;

TimeSection timeSection(int id) => switch (_day(id)) {
  0 when _ageMinutes(id) < _todayWindowMinutes => TimeSection.today,
  0 => TimeSection.earlierToday,
  1 => TimeSection.yesterday,
  _ => TimeSection.older,
};

List<int> matchingIds(Filter filter, String query, List<int> deleted) => [
  for (var id = 1; id <= itemCount; id++)
    if (filter.keeps(id) && 'row $id'.contains(query) && _binarySearch(deleted, id) < 0) id,
];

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

class ListModel extends ChangeNotifier {
  ListModel() : _visible = matchingIds(Filter.all, '', const []);

  int _filter = 0;
  String _query = '';
  final List<int> _deleted = [];
  final List<int> _selected = [];
  List<int> _visible;

  Filter get filter => Filter.values[_filter];

  String get query => _query;

  int get visibleLength => _visible.length;

  int? visibleAt(int index) => index >= 0 && index < _visible.length ? _visible[index] : null;

  int visibleIndexOf(int id) => _binarySearch(_visible, id);

  int get deletedCount => _deleted.length;

  int get selectedCount => _selected.length;

  bool get selecting => _selected.isNotEmpty;

  bool isDeleted(int id) => _binarySearch(_deleted, id) >= 0;

  bool isSelected(int id) => _selected.contains(id);

  void chooseFilter(int index) {
    if (index < 0 || index >= Filter.values.length || index == _filter) return;
    _filter = index;
    _refresh();
  }

  void setQuery(String text) {
    final wanted = text.trim().toLowerCase();
    if (wanted == _query) return;
    _query = wanted;
    _refresh();
  }

  bool delete(int id) {
    if (id < 1 || id > itemCount || isDeleted(id)) return false;
    final at = _deleted.indexWhere((n) => n > id);
    _deleted.insert(at < 0 ? _deleted.length : at, id);
    _selected.remove(id);
    _refresh();
    return true;
  }

  void restore(int id) {
    if (!_deleted.remove(id)) return;
    _refresh();
  }

  void select(int id) {
    if (id < 1 || id > itemCount || isDeleted(id) || isSelected(id)) return;
    _selected.add(id);
    notifyListeners();
  }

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
