import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'large_bar.dart';
import 'page_table.dart';
import 'pages_section.dart';
import 'soft_switch.dart';
import 'theme.dart';
import 'ui.dart';

/// The gallery's Home page.
class HomePage extends StatelessWidget {
  const HomePage({required this.state, super.key});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const LargeBar('Gallery'),
        Expanded(
          child: SingleChildScrollView(
            padding: const EdgeInsets.symmetric(horizontal: Space.l),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: Space.m,
              children: [
                Padding(
                  padding: const EdgeInsets.all(Space.xs),
                  child: MutedCaption(PageTable.subtitleLine),
                ),
                _CounterCard(state.count),
                _ThemeCard(state),
                const PagesSection(),
                const RoomBelow(),
              ],
            ),
          ),
        ),
      ],
    );
  }
}

class _CounterCard extends StatelessWidget {
  const _CounterCard(this.count);

  final ValueNotifier<int> count;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return AppCard(
      gap: Space.l,
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: Space.m,
          children: [
            const Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [_CounterTitle(), MutedCaption('A signal, no rebuild')],
              ),
            ),
            ValueListenableBuilder(
              valueListenable: count,
              builder: (context, value, _) => Semantics(
                liveRegion: true,
                child: Text('$value', style: AppType.number.style.copyWith(color: type.bodyLarge?.color)),
              ),
            ),
          ],
        ),
        Row(
          spacing: Space.s,
          children: [
            AppButton('Add one', ButtonVariant.filled, () => count.value++),
            AppButton('Reset', ButtonVariant.tonal, () => count.value = 0),
          ],
        ),
      ],
    );
  }
}

class _CounterTitle extends StatelessWidget {
  const _CounterTitle();

  @override
  Widget build(BuildContext context) => Text('Counter', style: Theme.of(context).textTheme.titleMedium);
}

class _ThemeCard extends StatelessWidget {
  const _ThemeCard(this.state);

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    return AppCard(
      padding: 0,
      gap: 0,
      children: [
        Padding(
          padding: const EdgeInsets.all(Space.l),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            spacing: Space.m,
            children: [
              Text('Theme', style: Theme.of(context).textTheme.labelLarge),
              _ThemeControl(state.themeMode),
            ],
          ),
        ),
        Divider(height: 1, thickness: 1, color: c.separator),
        ValueListenableBuilder(
          valueListenable: state.reduceMotion,
          builder: (context, reduced, _) => SwitchRow(
            title: 'Reduce motion',
            subtitle: 'Shorter, simpler transitions',
            value: reduced,
            onChanged: (on) => state.reduceMotion.value = on,
          ),
        ),
      ],
    );
  }
}

class _ThemeControl extends StatelessWidget {
  const _ThemeControl(this.mode);

  final ValueNotifier<ThemeMode> mode;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    return ValueListenableBuilder(
      valueListenable: mode,
      builder: (context, chosen, _) => SegmentedButton<ThemeMode>(
        showSelectedIcon: false,
        expandedInsets: EdgeInsets.zero,
        segments: [
          for (final (name, value) in PageTable.themeChoices)
            ButtonSegment(value: value, label: Text(name)),
        ],
        selected: {chosen},
        onSelectionChanged: (picked) => mode.value = picked.first,
        style: SegmentedButton.styleFrom(
          backgroundColor: c.segmentTrack,
          foregroundColor: c.onSegmentTrack,
          selectedBackgroundColor: c.segmentThumb,
          selectedForegroundColor: c.onSurface,
          side: BorderSide(color: c.separator),
          textStyle: Theme.of(context).textTheme.labelLarge,
        ),
      ),
    );
  }
}
