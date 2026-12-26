import 'package:material_ui/material_ui.dart';

import 'app_state.dart';
import 'large_bar.dart';
import 'page_table.dart';
import 'pages_section.dart';
import 'soft_switch.dart';
import 'theme.dart';
import 'ui.dart';

/// The home page, the Soft tree (crates/framebind-gallery/src/home.rs): a large title, then in a
/// scrolling column with 16 dp at the sides and 12 dp between parts the subtitle, a Counter card,
/// a Theme card with the Reduce motion row, and the Pages as a grouped list.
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
          // A SingleChildScrollView draws no scrollbar on Android, as the gallery and the twins.
          child: SingleChildScrollView(
            padding: const EdgeInsets.symmetric(horizontal: Space.l),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: Space.m,
              children: [
                // Lines up with the title, which sits 4 dp further in than the cards.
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

/// The Counter card: the count in Number type beside the title, and the two buttons under them.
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
            // Services announce it when it changes (the gallery's live count text).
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

/// The Theme card: the control and, under a line across the card, the Reduce motion row. The
/// card has no padding of its own, so the line and the row reach its edges.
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

/// The three theme choices on Material's `SegmentedButton`, in Soft's track, thumb and label
/// colours.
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
