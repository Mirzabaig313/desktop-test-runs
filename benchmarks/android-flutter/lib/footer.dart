import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import 'theme.dart';

/// The footer line's text in the gallery host's old two-number format (framebind-android
/// host.rs `stats_text` until 2026-11-25, `ui … ms · gpu … ms`): the last frame's UI time and
/// render time in ms with two decimals. The gallery now shows three numbers; this twin was a
/// one-time comparison and keeps two. Flutter's build time stands for the UI thread and its
/// raster time for the render thread.
String footerText(Duration ui, Duration gpu) {
  String ms(Duration d) => (d.inMicroseconds / 1000).toStringAsFixed(2);
  return 'ui ${ms(ui)} ms · gpu ${ms(gpu)} ms';
}

const footerPlaceholder = 'ui -- ms · gpu -- ms';

/// The newest timing of a frame other than [ownFrame], the frame the footer's last write drew,
/// or null. The engine reports a frame's timing up to a second after it, so a batch holding
/// only the footer's own frame must not write again: the footer would keep drawing at rest.
FrameTiming? footerSource(List<FrameTiming> timings, int ownFrame) {
  for (var i = timings.length - 1; i >= 0; i--) {
    if (timings[i].frameNumber != ownFrame) return timings[i];
  }
  return null;
}

/// The footer line below every page, as the gallery's and the Compose twin's: muted Caption,
/// one line, hidden from accessibility, at most once a second while frames are drawn.
///
/// Fed by `SchedulerBinding.addTimingsCallback`, which the engine calls with a batch of frame
/// timings about once a second in a release build. Writing the line asks for a frame of its
/// own: during motion it rides a frame drawn anyway, after the last frame of a motion it can
/// add one (README, parity table). That frame's own timing is skipped ([footerSource]), so
/// nothing is drawn at rest.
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

/// The footer line on a transparent Material, as it sits below every page.
class PageFooter extends StatelessWidget {
  const PageFooter({super.key});

  @override
  Widget build(BuildContext context) =>
      const Material(type: MaterialType.transparency, child: FooterLine());
}
