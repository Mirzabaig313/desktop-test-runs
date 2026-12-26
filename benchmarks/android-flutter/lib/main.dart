import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'controls_page.dart';
import 'feed_page.dart';
import 'footer.dart';
import 'sheets_page.dart';
import 'tab_shell.dart';
import 'theme.dart';
import 'transition_page.dart';

void main() => runApp(const FlutterTwinApp());

/// The routes `MainActivity` hands to Dart when the intent's string extra `open` is `feed`,
/// `sheets`, `transition` or `controls`.
const feedRoute = '/feed';
const sheetsRoute = '/sheets';
const transitionRoute = '/transition';
const controlsRoute = '/controls';

/// The first screen for the route the engine starts with: Feed, Sheets, Transition or Controls
/// for their routes, the tab shell (Home first) for every other route (`/` when the intent has
/// no `open` extra or another value).
Widget firstPage(String route, AppState state) => switch (route) {
  feedRoute => const FeedPage(),
  sheetsRoute => const SheetsPage(),
  transitionRoute => const TransitionPage(),
  controlsRoute => const ControlsPage(),
  _ => TabShell(state: state),
};

/// Whether the page lays out the safe area and the footer itself: Sheets does, so that its sheet
/// covers the whole window, the bars and the footer included.
bool pageOwnsFrame(String route) => route == sheetsRoute;

/// The app: Material 3 with the gallery's light and dark themes, the tab shell as the first route
/// unless the activity asked for another page (List is pushed with `Navigator.push` on a tab's
/// navigator, Back pops it), and the footer line below every page. Edge to edge, as Flutter apps
/// are by default on Android 15 and later: the bars have no colour of their own, their icons
/// follow the app's theme, and pages and footer sit inside the safe area.
class FlutterTwinApp extends StatefulWidget {
  const FlutterTwinApp({super.key});

  @override
  State<FlutterTwinApp> createState() => _FlutterTwinAppState();
}

class _FlutterTwinAppState extends State<FlutterTwinApp> {
  final AppState _state = AppState();

  @override
  void dispose() {
    _state.dispose();
    super.dispose();
  }

  // The scaffold does not resize for the keyboard: the shell hides its bar from the same inset
  // and the pages inside it resize themselves.
  Route<void> _firstRoute(String route) => MaterialPageRoute<void>(
    settings: const RouteSettings(name: Navigator.defaultRouteName),
    builder: (_) => Scaffold(resizeToAvoidBottomInset: false, body: firstPage(route, _state)),
  );

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: Listenable.merge([_state.themeMode, _state.reduceMotion]),
      builder: (context, _) => MaterialApp(
        title: 'Framebind Flutter Twin',
        debugShowCheckedModeBanner: false,
        theme: appTheme(Brightness.light),
        darkTheme: appTheme(Brightness.dark),
        themeMode: _state.themeMode.value,
        // One route only, so a heavy-screen page has no Home under it (the default would push
        // "/" under "/feed"), and Back leaves the app. The Navigator exists only when the app has
        // a route source, which `onGenerateRoute` is here; nothing pushes by name.
        onGenerateInitialRoutes: (route) => [_firstRoute(route)],
        onGenerateRoute: (settings) => _firstRoute(settings.name ?? Navigator.defaultRouteName),
        // The Reduce motion row tells Flutter's own animations through the accessibility flag.
        builder: (context, navigator) => MediaQuery(
          data: MediaQuery.of(context).copyWith(disableAnimations: _state.reduceMotion.value),
          child: _Frame(
            navigator: navigator!,
            ownsFrame: pageOwnsFrame(WidgetsBinding.instance.platformDispatcher.defaultRouteName),
          ),
        ),
      ),
    );
  }
}

/// The page area (the navigator) and the footer below it, inside the safe area; with
/// [ownsFrame] the navigator fills the window and the page places the safe area and footer.
class _Frame extends StatelessWidget {
  const _Frame({required this.navigator, required this.ownsFrame});

  final Widget navigator;
  final bool ownsFrame;

  @override
  Widget build(BuildContext context) {
    final dark = Theme.of(context).brightness == Brightness.dark;
    final icons = dark ? Brightness.light : Brightness.dark;
    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: SystemUiOverlayStyle(
        statusBarColor: Colors.transparent,
        statusBarIconBrightness: icons,
        systemNavigationBarColor: Colors.transparent,
        systemNavigationBarIconBrightness: icons,
        systemNavigationBarContrastEnforced: false,
      ),
      child: ColoredBox(
        color: AppColors.of(context).background,
        child: ownsFrame
            ? navigator
            : SafeArea(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Expanded(child: navigator),
                    const PageFooter(),
                  ],
                ),
              ),
      ),
    );
  }
}
