import 'package:flutter/foundation.dart';

import 'lucide.dart';

enum AppTab {
  home('Home', Lucide.house),
  pages('Pages', Lucide.layoutGrid),
  fields('Fields', Lucide.textCursorInput),
  lab('Lab', Lucide.flaskConical);

  const AppTab(this.label, this.icon);

  final String label;
  final IconPaths icon;
}

enum BackAction {
  pop,

  showHome,

  leave,
}

enum TabTap {
  switched,

  poppedToRoot,

  none,
}

class ShellModel extends ChangeNotifier {
  AppTab _tab = AppTab.home;
  int _pushed = 0;

  AppTab get tab => _tab;

  int get pushed => _pushed;

  TabTap select(AppTab tab) {
    if (tab != _tab) {
      _tab = tab;
      _pushed = 0;
      notifyListeners();
      return TabTap.switched;
    }
    return _pushed > 0 ? TabTap.poppedToRoot : TabTap.none;
  }

  void pagePushed() {
    _pushed++;
    notifyListeners();
  }

  void pagePopped() {
    if (_pushed == 0) return;
    _pushed--;
    notifyListeners();
  }

  BackAction get backAction {
    if (_pushed > 0) return BackAction.pop;
    return _tab == AppTab.home ? BackAction.leave : BackAction.showHome;
  }
}
