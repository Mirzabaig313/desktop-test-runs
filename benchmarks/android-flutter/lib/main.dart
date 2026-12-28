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

const feedRoute = '/feed';
const sheetsRoute = '/sheets';
const transitionRoute = '/transition';
const controlsRoute = '/controls';

Widget firstPage(String route, AppState state) => switch (route) {
  feedRoute => const FeedPage(),
  sheetsRoute => const SheetsPage(),
  transitionRoute => const TransitionPage(),
  controlsRoute => const ControlsPage(),
  _ => TabShell(state: state),
};

bool pageOwnsFrame(String route) => route == sheetsRoute;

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
        onGenerateInitialRoutes: (route) => [_firstRoute(route)],
        onGenerateRoute: (settings) => _firstRoute(settings.name ?? Navigator.defaultRouteName),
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
