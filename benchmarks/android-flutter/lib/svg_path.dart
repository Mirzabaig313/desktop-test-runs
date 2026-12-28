import 'dart:ui' show Offset, Path, Radius;

final RegExp _number = RegExp(r'[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?');

Path parseSvgPath(String d) {
  final reader = _Reader(d);
  final path = Path();
  var x = 0.0, y = 0.0, startX = 0.0, startY = 0.0;
  String? command;
  var first = true;
  while (reader.skipSeparators()) {
    if (reader.atLetter) {
      command = reader.letter();
      if (first && command != 'M' && command != 'm') {
        throw FormatException('path data must start with a move', d);
      }
      first = false;
      if (command == 'Z' || command == 'z') {
        path.close();
        x = startX;
        y = startY;
        continue;
      }
    } else if (command == null || command == 'Z' || command == 'z') {
      throw FormatException('numbers without a command', d, reader.position);
    }
    final relative = command == command.toLowerCase();
    switch (command.toUpperCase()) {
      case 'M':
        (x, y) = _point(reader, x, y, relative);
        path.moveTo(x, y);
        startX = x;
        startY = y;
        command = relative ? 'l' : 'L';
      case 'L':
        (x, y) = _point(reader, x, y, relative);
        path.lineTo(x, y);
      case 'H':
        x = reader.number() + (relative ? x : 0);
        path.lineTo(x, y);
      case 'V':
        y = reader.number() + (relative ? y : 0);
        path.lineTo(x, y);
      case 'C':
        final (x1, y1) = _point(reader, x, y, relative);
        final (x2, y2) = _point(reader, x, y, relative);
        (x, y) = _point(reader, x, y, relative);
        path.cubicTo(x1, y1, x2, y2, x, y);
      case 'A':
        (x, y) = _arc(reader, path, x, y, relative);
      default:
        throw FormatException('unsupported path command "$command"', d, reader.position);
    }
  }
  return path;
}

(double, double) _point(_Reader reader, double x, double y, bool relative) {
  final px = reader.number();
  final py = reader.number();
  return relative ? (x + px, y + py) : (px, py);
}

(double, double) _arc(_Reader reader, Path path, double x, double y, bool relative) {
  final rx = reader.number().abs();
  final ry = reader.number().abs();
  final rotation = reader.number();
  final large = reader.flag();
  final sweep = reader.flag();
  final (ex, ey) = _point(reader, x, y, relative);
  if (rx == 0 || ry == 0) {
    path.lineTo(ex, ey);
  } else {
    path.arcToPoint(
      Offset(ex, ey),
      radius: Radius.elliptical(rx, ry),
      rotation: rotation,
      largeArc: large,
      clockwise: sweep,
    );
  }
  return (ex, ey);
}

class _Reader {
  _Reader(this._d);

  final String _d;
  int position = 0;

  bool skipSeparators() {
    while (position < _d.length && (_d[position] == ' ' || _d[position] == ',' || _d[position] == '\n')) {
      position++;
    }
    return position < _d.length;
  }

  bool get atLetter => RegExp('[A-Za-z]').hasMatch(_d[position]);

  String letter() => _d[position++];

  double number() {
    skipSeparators();
    final match = _number.matchAsPrefix(_d, position);
    if (match == null) throw FormatException('a number is missing', _d, position);
    position = match.end;
    return double.parse(match.group(0)!);
  }

  bool flag() {
    skipSeparators();
    if (position >= _d.length || (_d[position] != '0' && _d[position] != '1')) {
      throw FormatException('an arc flag is missing', _d, position);
    }
    return _d[position++] == '1';
  }
}
