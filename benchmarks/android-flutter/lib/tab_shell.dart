import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'home.dart';
import 'pages_page.dart';
import 'placeholder_page.dart';
import 'shell_model.dart';
import 'soft_tab_bar.dart';

/// The tab shell (the gallery's tab_form.rs): the bottom bar under one navigator for each tab,
/// whose root is the tab's page. One navigator is alive at a time, so a tab switch drops the
/// pages pushed on the tab left. A page opened from a row is pushed on the shown tab's navigator
/// and the bar stays; tapping the chosen tab pops to its root; the bar goes while the keyboard
/// is up (`viewInsets`, where the gallery uses the focus in a text field as its stand-in).
///
/// System Back is the shell's through one `PopScope` over both: [ShellModel.backAction] says
/// whether it pops a page, shows Home, or lets the app leave (`canPop` is true only then).
class TabShell extends StatefulWidget {
  const TabShell({required this.state, super.key});

  final AppState state;

  @override
  State<TabShell> createState() => _TabShellState();
}

class _TabShellState extends State<TabShell> {
  final ShellModel _model = ShellModel();
  GlobalKey<NavigatorState> _navKey = GlobalKey<NavigatorState>();
  late _DepthObserver _observer = _DepthObserver(_model);

  @override
  void dispose() {
    _model.dispose();
    super.dispose();
  }

  void _open(int index) {
    final tab = AppTab.values[index];
    switch (_model.select(tab)) {
      case TabTap.switched:
        // A new navigator, so the pages pushed on the tab left are dropped.
        _navKey = GlobalKey<NavigatorState>();
        _observer = _DepthObserver(_model);
      case TabTap.poppedToRoot:
        _navKey.currentState?.popUntil((route) => route.isFirst);
      case TabTap.none:
        break;
    }
  }

  void _back(bool didPop, Object? result) {
    if (didPop) return;
    switch (_model.backAction) {
      case BackAction.pop:
        _navKey.currentState?.maybePop();
      case BackAction.showHome:
        _open(AppTab.home.index);
      case BackAction.leave:
        break;
    }
  }

  Widget _root(AppTab tab) => switch (tab) {
    AppTab.home => HomePage(state: widget.state),
    AppTab.pages => const PagesPage(),
    AppTab.fields => const PlaceholderPage('Fields'),
    AppTab.lab => const PlaceholderPage('Lab'),
  };

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: _model,
      builder: (context, _) {
        final tab = _model.tab;
        final keyboardUp = MediaQuery.viewInsetsOf(context).bottom > 0;
        return PopScope(
          canPop: _model.backAction == BackAction.leave,
          onPopInvokedWithResult: _back,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: Navigator(
                  key: _navKey,
                  observers: [_observer],
                  onGenerateRoute: (settings) => MaterialPageRoute<void>(
                    settings: settings,
                    builder: (_) => Scaffold(body: _root(tab)),
                  ),
                ),
              ),
              if (!keyboardUp)
                SoftTabBar(
                  tabs: [for (final t in AppTab.values) (t.label, t.icon)],
                  selected: tab.index,
                  onOpen: _open,
                ),
            ],
          ),
        );
      },
    );
  }
}

/// Reports the pages pushed on and popped off a tab's navigator to the model (the tab's own
/// root route, pushed with no route below it, is not a page).
class _DepthObserver extends NavigatorObserver {
  _DepthObserver(this._model);

  final ShellModel _model;

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) {
    if (previousRoute != null) _model.pagePushed();
  }

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) => _model.pagePopped();

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) => _model.pagePopped();
}
