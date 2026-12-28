import 'dart:io';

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

double f32(String source, String name) {
  final found = RegExp('const $name: f32 = ([\\d.]+);').firstMatch(source);
  if (found == null) throw StateError('no const $name');
  return double.parse(found.group(1)!);
}

int u16(String source, String name) {
  final found = RegExp('const $name: u16 = (\\d+);').firstMatch(source);
  if (found == null) throw StateError('no const $name');
  return int.parse(found.group(1)!);
}

String statement(String source, String name) {
  final start = source.indexOf('const $name:');
  if (start < 0) throw StateError('no const $name');
  return source.substring(start, source.indexOf(';\n', start));
}

List<double> newArgs(String statement) {
  final open = statement.indexOf('::new(') + '::new('.length;
  final args = statement.substring(open, statement.indexOf(')', open));
  return [for (final part in args.split(',')) ?double.tryParse(part.trim())];
}

double field(String source, String name) {
  final found = RegExp('\\b$name: ([\\d.]+),').firstMatch(source);
  if (found == null) throw StateError('no field $name');
  return double.parse(found.group(1)!);
}

List<String> touchControls(String controls) {
  final found = RegExp(r'TOUCH_CONTROLS: Controls = Controls::new\(([^)]*)\)').firstMatch(controls);
  if (found == null) throw StateError('no TOUCH_CONTROLS');
  return [for (final part in found.group(1)!.split(',')) part.trim()];
}
