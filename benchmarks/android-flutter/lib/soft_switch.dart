import 'package:flutter/physics.dart';
import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'theme.dart';

const switchTrackKey = ValueKey<String>('switch-track');

({double left, double width}) knobGeometry(double at, {required bool pressed}) {
  final widen = pressed ? SwitchTokens.pressWiden : 0.0;
  const off = SwitchTokens.knobInset;
  const on = SwitchTokens.trackWidth - SwitchTokens.knobInset - SwitchTokens.knobWidth;
  return (left: off + (on - off) * at - widen * at, width: SwitchTokens.knobWidth + widen);
}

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
        child: ConstrainedBox(
          constraints: const BoxConstraints(minWidth: Space.minTouch, minHeight: Space.minTouch),
          child: Center(child: faded),
        ),
      ),
    );
  }
}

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
