import 'package:flutter/foundation.dart';

import 'lucide.dart';

/// The tabs of the bottom bar, in the order the bar shows them (the gallery's `Tab`).
enum AppTab {
  home('Home', Lucide.house),
  pages('Pages', Lucide.layoutGrid),
  fields('Fields', Lucide.textCursorInput),
  lab('Lab', Lucide.flaskConical);

  const AppTab(this.label, this.icon);

  final String label;
  final IconPaths icon;
}

/// What system Back does in the shell.
enum BackAction {
  /// Pop the page pushed on the shown tab.
  pop,

  /// At another tab's root: show the Home tab.
  showHome,

  /// At Home's root: the app leaves.
  leave,
}

/// What a tap on a tab of the bar did.
enum TabTap {
  /// Another tab is shown, and the pushed pages are dropped.
  switched,

  /// The chosen tab was tapped with pages pushed on it: they pop to its root.
  poppedToRoot,

  /// The chosen tab was tapped at its root.
  none,
}

/// The tab shell's rules, apart from the widgets (the gallery's `tab_form.rs`): the tab shown and
/// how many pages are pushed on it. One navigator is alive at a time, so a tab switch drops the
/// pushed pages; the navigator's observer reports each push and pop.
class ShellModel extends ChangeNotifier {
  AppTab _tab = AppTab.home;
  int _pushed = 0;

  AppTab get tab => _tab;

  int get pushed => _pushed;

  /// A tap on [tab]. Popping to the root is the navigator's to do; the pops arrive through
  /// [pagePopped].
  TabTap select(AppTab tab) {
    if (tab != _tab) {
      _tab = tab;
      _pushed = 0;
      notifyListeners();
      return TabTap.switched;
    }
    return _pushed > 0 ? TabTap.poppedToRoot : TabTap.none;
  }

  /// A page was pushed on the shown tab.
  void pagePushed() {
    _pushed++;
    notifyListeners();
  }

  /// A page was popped off the shown tab; a pop at a root is ignored.
  void pagePopped() {
    if (_pushed == 0) return;
    _pushed--;
    notifyListeners();
  }

  /// What Back does now: pop a pushed page, else show Home from another tab, else leave.
  BackAction get backAction {
    if (_pushed > 0) return BackAction.pop;
    return _tab == AppTab.home ? BackAction.leave : BackAction.showHome;
  }
}
