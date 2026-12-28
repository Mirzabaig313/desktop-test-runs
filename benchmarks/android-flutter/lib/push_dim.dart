import 'package:material_ui/material_ui.dart';

// The page below a push is dimmed with black. The gallery darkens the page's own colors.

const pushDim = 0.3;

const pushDimKey = ValueKey<String>('push-dim');

int pushDimAlpha(double cover) {
  if (!cover.isFinite) return 0;
  return (pushDim * cover.clamp(0.0, 1.0) * 255).round();
}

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
