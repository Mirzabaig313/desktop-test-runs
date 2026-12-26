import 'package:flutter/physics.dart';
import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'theme.dart';

/// The key of a switch's track, which the tests measure.
const switchTrackKey = ValueKey<String>('switch-track');

/// The knob's geometry (switch.rs `draw_knob`): its start edge and width in dp from the track's
/// start at [at] (0 off, 1 on). While [pressed] it is [SwitchTokens.pressWiden] wider, toward
/// where it is going: the edge it leaves stays.
({double left, double width}) knobGeometry(double at, {required bool pressed}) {
  final widen = pressed ? SwitchTokens.pressWiden : 0.0;
  const off = SwitchTokens.knobInset;
  const on = SwitchTokens.trackWidth - SwitchTokens.knobInset - SwitchTokens.knobWidth;
  return (left: off + (on - off) * at - widen * at, width: SwitchTokens.knobWidth + widen);
}

/// Soft's switch: a 44 x 26 track with a 22 dp knob that widens 4 dp while pressed and slides on
/// a spring of stiffness 900 and damping ratio 0.85. Material's `Switch` is 52 x 32 and takes no
/// size, so this one is drawn. With [onChanged] null it only draws (the row around it takes the
/// touch). [label] names it for accessibility services.
class SoftSwitch extends StatefulWidget {
  const SoftSwitch({
    required this.value,
    required this.onChanged,
    this.enabled = true,
    this.label,
    super.key,
  });

  final bool value;
  final ValueChanged<bool>? onChanged;
  final bool enabled;
  final String? label;

  @override
  State<SoftSwitch> createState() => _SoftSwitchState();
}

class _SoftSwitchState extends State<SoftSwitch> with SingleTickerProviderStateMixin {
  static final _spring = SpringDescription.withDampingRatio(
    mass: 1,
    stiffness: SwitchTokens.slideStiffness,
    ratio: SwitchTokens.slideDampingRatio,
  );

  late final AnimationController _at = AnimationController.unbounded(
    vsync: this,
    value: widget.value ? 1 : 0,
  );
  bool _pressed = false;

  @override
  void didUpdateWidget(SoftSwitch old) {
    super.didUpdateWidget(old);
    if (old.value != widget.value) {
      _at.animateWith(SpringSimulation(_spring, _at.value, widget.value ? 1 : 0, _at.velocity));
    }
  }

  @override
  void dispose() {
    _at.dispose();
    super.dispose();
  }

  void _press(bool down) {
    if (_pressed != down) setState(() => _pressed = down);
  }

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final usable = widget.enabled && widget.onChanged != null;
    final track = AnimatedBuilder(
      animation: _at,
      builder: (context, _) {
        final knob = knobGeometry(_at.value, pressed: _pressed);
        return Container(
          key: switchTrackKey,
          width: SwitchTokens.trackWidth,
          height: SwitchTokens.trackHeight,
          decoration: BoxDecoration(
            color: widget.value ? c.switchOn : c.switchOff,
            borderRadius: BorderRadius.circular(Space.radiusFull),
          ),
          child: Stack(
            children: [
              Positioned(
                left: knob.left,
                top: SwitchTokens.knobInset,
                width: knob.width,
                height: SwitchTokens.trackHeight - 2 * SwitchTokens.knobInset,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: c.switchKnob,
                    borderRadius: BorderRadius.circular(Space.radiusFull),
                    boxShadow: const [
                      BoxShadow(
                        color: Color.fromARGB(SwitchTokens.knobShadowAlpha, 9, 9, 11),
                        offset: Offset(0, SwitchTokens.knobShadowDy),
                        blurRadius: SwitchTokens.knobShadowSigma * 2,
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
    final faded = Opacity(opacity: widget.enabled ? 1 : SwitchTokens.disabledOpacity, child: track);
    if (widget.onChanged == null) return faded;
    return Semantics(
      label: widget.label,
      toggled: widget.value,
      enabled: widget.enabled,
      onTap: usable ? () => widget.onChanged!(!widget.value) : null,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: usable ? () => widget.onChanged!(!widget.value) : null,
        onTapDown: usable ? (_) => _press(true) : null,
        onTapUp: (_) => _press(false),
        onTapCancel: () => _press(false),
        // The 48 dp touch target around the 44 x 26 track.
        child: ConstrainedBox(
          constraints: const BoxConstraints(minWidth: Space.minTouch, minHeight: Space.minTouch),
          child: Center(child: faded),
        ),
      ),
    );
  }
}

/// Soft's switch row: the title in Body at weight 500, an optional Caption subtitle in the muted
/// colour, the switch at the end, 16 dp at the sides and 12 dp between the parts, at least 56 dp
/// tall (68 with a subtitle). The whole row takes the touch.
class SwitchRow extends StatelessWidget {
  const SwitchRow({
    required this.title,
    required this.value,
    required this.onChanged,
    this.subtitle,
    super.key,
  });

  final String title;
  final String? subtitle;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    final c = AppColors.of(context);
    return Semantics(
      toggled: value,
      label: title,
      hint: subtitle,
      onTap: () => onChanged(!value),
      excludeSemantics: true,
      child: InkWell(
        onTap: () => onChanged(!value),
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: subtitle != null ? ListTokens.twoLineHeight : ListTokens.oneLineHeight,
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: ListTokens.rowPadding,
              vertical: Space.xs,
            ),
            child: Row(
              spacing: ListTokens.leadingGap,
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        title,
                        style: type.bodyLarge?.copyWith(
                          fontWeight: FontWeight.values[SwitchTokens.titleWeight ~/ 100 - 1],
                        ),
                      ),
                      if (subtitle != null)
                        Text(subtitle!, style: type.bodySmall?.copyWith(color: c.onSurfaceMuted)),
                    ],
                  ),
                ),
                SoftSwitch(value: value, onChanged: null),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
