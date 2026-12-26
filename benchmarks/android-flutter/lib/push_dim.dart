import 'package:material_ui/material_ui.dart';

// What a push draws besides the slide (navigator.rs): the page below dimmed by 0.3 times how much
// of it the pushed page covers. This twin draws black over the page below; since 2026-12-05 the
// gallery darkens the page's own colours by the same amount. The pushed page's own opaque
// background is the Scaffold's, which `appTheme` sets to the theme background.

/// The black over the page below a fully pushed one.
const pushDim = 0.3;

/// The key of the dim's `ColoredBox`, drawn only while its alpha is above 0.
const pushDimKey = ValueKey<String>('push-dim');

/// The alpha (0 to 255) of the black over the page below for a [cover] from 0 to 1, in the
/// gallery's 8-bit steps. A cover outside 0 to 1 is clamped and one that is not a number dims
/// nothing, as the gallery's `Screen::cover`.
int pushDimAlpha(double cover) {
  if (!cover.isFinite) return 0;
  return (pushDim * cover.clamp(0.0, 1.0) * 255).round();
}

/// The page transitions of the app: the platform's default ones, with the gallery's dim over the
/// page below. The cover is the route above's own animation (`secondaryAnimation`), so the dim
/// follows the slide the platform draws; Flutter's default transition is a fade and a short
/// slide, not the gallery's spring slide.
class DimmedPageTransitionsBuilder extends PageTransitionsBuilder {
  const DimmedPageTransitionsBuilder();

  static const _delegate = PredictiveBackPageTransitionsBuilder();

  @override
  Duration get transitionDuration => _delegate.transitionDuration;

  @override
  Widget buildTransitions<T>(
    PageRoute<T> route,
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    return _delegate.buildTransitions(
      route,
      context,
      animation,
      secondaryAnimation,
      PushDim(cover: secondaryAnimation, child: child),
    );
  }
}

/// [child] with black over it at [pushDim] times [cover]. The box is built only while it has an
/// alpha, so a page at rest has no extra layer.
class PushDim extends StatelessWidget {
  const PushDim({super.key, required this.cover, required this.child});

  final Animation<double> cover;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Stack(
      fit: StackFit.passthrough,
      children: [
        child,
        Positioned.fill(
          child: IgnorePointer(
            child: AnimatedBuilder(
              animation: cover,
              builder: (context, _) {
                final alpha = pushDimAlpha(cover.value);
                if (alpha == 0) return const SizedBox.shrink();
                return ColoredBox(key: pushDimKey, color: Color.fromARGB(alpha, 0, 0, 0));
              },
            ),
          ),
        ),
      ],
    );
  }
}
