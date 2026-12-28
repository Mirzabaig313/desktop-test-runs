import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import 'theme.dart';

String footerText(Duration ui, Duration gpu) {
  String ms(Duration d) => (d.inMicroseconds / 1000).toStringAsFixed(2);
  return 'ui ${ms(ui)} ms · gpu ${ms(gpu)} ms';
}

const footerPlaceholder = 'ui -- ms · gpu -- ms';

FrameTiming? footerSource(List<FrameTiming> timings, int ownFrame) {
  for (var i = timings.length - 1; i >= 0; i--) {
    if (timings[i].frameNumber != ownFrame) return timings[i];
  }
  return null;
}

class FooterLine extends StatefulWidget {
  const FooterLine({super.key});

  @override
  State<FooterLine> createState() => _FooterLineState();
}

class _FooterLineState extends State<FooterLine> {
  static const _period = Duration(seconds: 1);
  String _line = footerPlaceholder;
  final Stopwatch _sinceShown = Stopwatch();
  int _ownFrame = -1;

  void _onTimings(List<FrameTiming> timings) {
    if (_sinceShown.isRunning && _sinceShown.elapsed < _period) return;
    final source = footerSource(timings, _ownFrame);
    if (source == null) return;
    _sinceShown
      ..reset()
      ..start();
    setState(() => _line = footerText(source.buildDuration, source.rasterDuration));
    SchedulerBinding.instance.addPostFrameCallback(
      (_) => _ownFrame = SchedulerBinding.instance.platformDispatcher.frameData.frameNumber,
    );
  }

  @override
  void initState() {
    super.initState();
    SchedulerBinding.instance.addTimingsCallback(_onTimings);
  }

  @override
  void dispose() {
    SchedulerBinding.instance.removeTimingsCallback(_onTimings);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ExcludeSemantics(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(Space.l, Space.xs, Space.l, Space.s),
        child: Text(
          _line,
          style: Theme.of(context).textTheme.bodySmall
              ?.copyWith(color: AppColors.of(context).onSurfaceMuted),
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
        ),
      ),
    );
  }
}

class PageFooter extends StatelessWidget {
  const PageFooter({super.key});

  @override
  Widget build(BuildContext context) =>
      const Material(type: MaterialType.transparency, child: FooterLine());
}
