import 'dart:io';

/// The framework's own sources, which the token, fixture and table tests read: a value copied
/// into the twin fails a test when it differs from the file it was copied from.
///
/// [path] is relative to the repository's root; the file is found by walking up from the test's working
/// folder (the twin's own).
String readFramework(String path) {
  Directory? dir = Directory.current.absolute;
  while (dir != null) {
    final file = File('${dir.path}/$path');
    if (file.existsSync()) return file.readAsStringSync();
    final parent = dir.parent;
    dir = parent.path == dir.path ? null : parent;
  }
  throw StateError("$path not found above the test's working directory");
}

/// The number of `const NAME: f32 = 12.0;` in [source].
double f32(String source, String name) {
  final found = RegExp('const $name: f32 = ([\\d.]+);').firstMatch(source);
  if (found == null) throw StateError('no const $name');
  return double.parse(found.group(1)!);
}

/// A `const NAME: u16 = 500;`.
int u16(String source, String name) {
  final found = RegExp('const $name: u16 = (\\d+);').firstMatch(source);
  if (found == null) throw StateError('no const $name');
  return int.parse(found.group(1)!);
}

/// The statement `const NAME: ... = ...;` of [source], to its closing `;` at a line's end.
String statement(String source, String name) {
  final start = source.indexOf('const $name:');
  if (start < 0) throw StateError('no const $name');
  return source.substring(start, source.indexOf(';\n', start));
}

/// The numbers among the arguments of the first `Type::new(...)` call in [statement].
List<double> newArgs(String statement) {
  final open = statement.indexOf('::new(') + '::new('.length;
  final args = statement.substring(open, statement.indexOf(')', open));
  return [for (final part in args.split(',')) ?double.tryParse(part.trim())];
}

/// A struct literal's `name: 12.0,`.
double field(String source, String name) {
  final found = RegExp('\\b$name: ([\\d.]+),').firstMatch(source);
  if (found == null) throw StateError('no field $name');
  return double.parse(found.group(1)!);
}

/// The arguments of `TOUCH_CONTROLS: Controls = Controls::new(...)` in controls.rs, as written.
List<String> touchControls(String controls) {
  final found = RegExp(r'TOUCH_CONTROLS: Controls = Controls::new\(([^)]*)\)').firstMatch(controls);
  if (found == null) throw StateError('no TOUCH_CONTROLS');
  return [for (final part in found.group(1)!.split(',')) part.trim()];
}
