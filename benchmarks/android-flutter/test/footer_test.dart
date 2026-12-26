import 'dart:ui' show FrameTiming;

import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/footer.dart';

void main() {
  test("its own frame alone does not write", () {
    FrameTiming timing(int frame) => FrameTiming(
      vsyncStart: 0,
      buildStart: 0,
      buildFinish: 0,
      rasterStart: 0,
      rasterFinish: 0,
      rasterFinishWallTime: 0,
      frameNumber: frame,
    );
    expect(footerSource([timing(7)], 7), isNull);
    expect(footerSource([], 7), isNull);
    expect(footerSource([timing(5), timing(6), timing(7)], 7)?.frameNumber, 6);
  });

  test('footer text has two decimals in ms', () {
    expect(
      footerText(const Duration(microseconds: 1234), const Duration(microseconds: 50)),
      'ui 1.23 ms · gpu 0.05 ms',
    );
  });
}
