import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/shell_model.dart';

import 'support/framework_source.dart';

/// The tab shell's back-stack rules (the gallery's `tab_form.rs`): one stack for each tab, a
/// tab switch drops the pushed pages, Back pops, then shows Home, then leaves.
void main() {
  test('the tabs are the gallerys in its order', () {
    final source = readFramework('crates/framebind-gallery/src/tab_form.rs');
    final labels = [
      for (final m in RegExp(r'Tab::\w+ => "(\w+)",').allMatches(source)) m.group(1)!,
    ];
    expect([for (final t in AppTab.values) t.label], labels);
    expect(labels, ['Home', 'Pages', 'Fields', 'Lab']);
  });

  test('back pops, shows Home, then leaves', () {
    final m = ShellModel();
    expect(m.backAction, BackAction.leave);
    m.select(AppTab.pages);
    expect(m.backAction, BackAction.showHome);
    m.pagePushed();
    expect(m.backAction, BackAction.pop);
    m.pagePopped();
    expect(m.backAction, BackAction.showHome);
    m.select(AppTab.home);
    expect(m.backAction, BackAction.leave);
  });

  test('a Home page pops before Back leaves', () {
    final m = ShellModel();
    m.pagePushed();
    expect(m.backAction, BackAction.pop);
    m.pagePopped();
    expect(m.backAction, BackAction.leave);
  });

  test('a tab switch drops the pushed pages', () {
    final m = ShellModel();
    m.pagePushed();
    m.pagePushed();
    expect(m.select(AppTab.lab), TabTap.switched);
    expect((m.tab, m.pushed), (AppTab.lab, 0));
  });

  test('tapping the chosen tab pops to its root', () {
    final m = ShellModel();
    m.select(AppTab.pages);
    m.pagePushed();
    expect(m.select(AppTab.pages), TabTap.poppedToRoot);
    // The pages leave through the navigator, whose observer reports each pop.
    expect(m.pushed, 1);
    m.pagePopped();
    expect(m.select(AppTab.pages), TabTap.none);
    expect(m.tab, AppTab.pages);
  });

  test('a pop at a root is ignored', () {
    final m = ShellModel();
    m.pagePopped();
    expect(m.pushed, 0);
  });

  test('the model tells listeners of changes', () {
    final m = ShellModel();
    var calls = 0;
    m.addListener(() => calls++);
    m.select(AppTab.fields);
    m.pagePushed();
    m.pagePopped();
    expect(calls, 3);
    m.select(AppTab.fields);
    expect(calls, 3);
  });
}
