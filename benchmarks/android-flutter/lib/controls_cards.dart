import 'package:material_ui/material_ui.dart';

import 'avatar.dart';
import 'control_tokens.dart';
import 'controls_fixtures.dart';
import 'grouped_list.dart';
import 'large_bar.dart';
import 'lucide.dart';
import 'search_field.dart';
import 'soft_chip.dart';
import 'soft_switch.dart';
import 'soft_tab_bar.dart';
import 'theme.dart';
import 'ui.dart';

/// The cards of the Controls page after the tokens card, in the gallery's order. Each is the
/// gallery's card with its header and texts (`ControlsFixtures`, read against `control_states/`).

/// The top bar's card: the standard form, the standard form with a subtitle and two buttons, the
/// large title, and the large title with a subtitle and two buttons. The four buttons count their
/// taps in one line under the header.
class TopBarCard extends StatefulWidget {
  const TopBarCard({super.key});

  @override
  State<TopBarCard> createState() => _TopBarCardState();
}

class _TopBarCardState extends State<TopBarCard> {
  int _taps = 0;

  void _tap() => setState(() => _taps++);

  @override
  Widget build(BuildContext context) {
    return AppCard(
      children: [
        const CardHeader('Top bar', 'standard and large'),
        // Caption in the default text colour, as the gallery's line (not the muted caption).
        Text(ControlsFixtures.topBarTapsText(_taps), style: Theme.of(context).textTheme.bodySmall),
        const MutedCaption('Standard'),
        const StandardBar('Details'),
        const MutedCaption('Standard, a subtitle and two buttons'),
        StandardBar(
          'Inbox',
          subtitle: '3 unread',
          actions: const [(Lucide.search, 'Search'), (Lucide.refreshCw, 'Refresh')],
          onAction: _tap,
        ),
        const MutedCaption('Large title'),
        const LargeBar('Gallery'),
        const MutedCaption('Large title, a subtitle and two buttons'),
        LargeBar(
          'Gallery',
          subtitle: '9 pages and 2 plugins',
          actions: const [(Lucide.search, 'Search'), (Lucide.ellipsis, 'More')],
          onAction: _tap,
        ),
      ],
    );
  }
}

/// The switch card: four switches in their states, a divider and two switch rows.
class SwitchCard extends StatefulWidget {
  const SwitchCard({super.key});

  @override
  State<SwitchCard> createState() => _SwitchCardState();
}

class _SwitchCardState extends State<SwitchCard> {
  bool _reduce = false;
  bool _wifi = true;

  @override
  Widget build(BuildContext context) {
    return AppCard(
      children: [
        const CardHeader('Switch', 'tap it, or Tab and Space'),
        for (final (label, on, enabled) in ControlsFixtures.switchStates)
          _SwitchState(label, on, enabled),
        Divider(height: 1, color: AppColors.of(context).separator),
        SwitchRow(
          title: 'Reduce motion',
          subtitle: 'Shorter, simpler transitions',
          value: _reduce,
          onChanged: (on) => setState(() => _reduce = on),
        ),
        SwitchRow(title: 'Wi-Fi', value: _wifi, onChanged: (on) => setState(() => _wifi = on)),
        const MutedCaption('A press widens the knob; Tab shows the focus ring.'),
      ],
    );
  }
}

/// One switch that starts [on], with [label] beside it; it keeps its own state.
class _SwitchState extends StatefulWidget {
  const _SwitchState(this.label, this.on, this.enabled);

  final String label;
  final bool on;
  final bool enabled;

  @override
  State<_SwitchState> createState() => _SwitchStateState();
}

class _SwitchStateState extends State<_SwitchState> {
  late bool _on = widget.on;

  @override
  Widget build(BuildContext context) {
    return Row(
      spacing: Space.s,
      children: [
        Expanded(child: MutedCaption(widget.label)),
        SoftSwitch(
          value: _on,
          onChanged: (next) => setState(() => _on = next),
          enabled: widget.enabled,
          label: '${widget.label} switch',
        ),
      ],
    );
  }
}

/// The chips' card: a row that chooses one of four, and a chip in each state the design draws.
class ChipCard extends StatefulWidget {
  const ChipCard({super.key});

  @override
  State<ChipCard> createState() => _ChipCardState();
}

class _ChipCardState extends State<ChipCard> {
  int _choice = 0;

  @override
  Widget build(BuildContext context) {
    return AppCard(
      children: [
        const CardHeader('Chips', 'one choice of four'),
        ChipRow(
          label: 'Filter',
          chips: [
            for (final (index, name) in ControlsFixtures.filters.indexed)
              SoftChip(name, selected: _choice == index, onTap: () => setState(() => _choice = index)),
          ],
        ),
        const MutedCaption('Rest, chosen, with an icon, disabled'),
        Wrap(
          spacing: ChipTokens.gap,
          children: [
            SoftChip('Rest', selected: false, onTap: () {}),
            SoftChip('Chosen', selected: true, onTap: () {}),
            SoftChip('Favourites', selected: true, onTap: () {}, icon: Lucide.star),
            const SoftChip('Disabled', selected: false, onTap: null),
          ],
        ),
      ],
    );
  }
}

/// The avatar card: three rows with an avatar each, and a labelled avatar beside a caption.
class AvatarCard extends StatefulWidget {
  const AvatarCard({super.key});

  @override
  State<AvatarCard> createState() => _AvatarCardState();
}

class _AvatarCardState extends State<AvatarCard> {
  bool _chosen = false;

  @override
  Widget build(BuildContext context) {
    return AppCard(
      children: [
        const CardHeader('Avatar', 'tap the first row'),
        ListSection('People', [
          RowSpec(
            'Ana Brown',
            subtitle: 'Tap to select',
            leading: Leading.avatar,
            leadingWidget: Avatar('AB', selected: _chosen),
            selected: _chosen,
            onTap: () => setState(() => _chosen = !_chosen),
          ),
          const RowSpec(
            'Ben Cole',
            subtitle: 'At rest',
            leading: Leading.avatar,
            leadingWidget: Avatar('BC'),
          ),
          const RowSpec(
            'Cy Diaz',
            subtitle: 'Always selected',
            leading: Leading.avatar,
            leadingWidget: Avatar('CD', selected: true),
            selected: true,
          ),
        ]),
        const Row(
          spacing: Space.m,
          children: [
            Avatar('DE', selected: true, label: 'Dana Evans, selected'),
            Expanded(child: MutedCaption('A labelled avatar is an image for a screen reader.')),
          ],
        ),
      ],
    );
  }
}

/// The grouped list card: a section of four rows and a section with a switch row.
class GroupedListCard extends StatefulWidget {
  const GroupedListCard({super.key});

  @override
  State<GroupedListCard> createState() => _GroupedListCardState();
}

class _GroupedListCardState extends State<GroupedListCard> {
  int _taps = 0;
  bool _chosen = false;
  bool _reduce = false;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    return AppCard(
      children: [
        const CardHeader('Grouped list', 'tap a row, or Tab and Enter'),
        ListSection(
          'States',
          count: '4',
          [
            RowSpec(
              'Rest',
              subtitle: 'Tile, subtitle, value, chevron',
              value: '$_taps',
              chevron: true,
              leading: Leading.tile,
              leadingWidget: IconTile(Lucide.list, c.tileOrange),
              onTap: () => setState(() => _taps++),
            ),
            RowSpec(
              'Selectable',
              subtitle: 'A tap chooses it',
              leading: Leading.tile,
              leadingWidget: IconTile(Lucide.star, c.tilePurple),
              selected: _chosen,
              onTap: () => setState(() => _chosen = !_chosen),
            ),
            const RowSpec('Plain text', subtitle: 'No tap, no focus stop'),
            RowSpec(
              'Disabled',
              subtitle: 'Faint text, no tap',
              leading: Leading.tile,
              leadingWidget: IconTile(Lucide.settings, c.tileGreen),
              enabled: false,
              onTap: () {},
            ),
          ],
        ),
        ListSection('With a switch', [
          RowSpec(
            'Reduce motion',
            subtitle: 'Shorter, simpler transitions',
            switched: _reduce,
            onTap: () => setState(() => _reduce = !_reduce),
          ),
          RowSpec('Theme', value: 'System', chevron: true, onTap: () {}),
        ]),
        const MutedCaption('A press fills the row; Tab shows the focus ring.'),
      ],
    );
  }
}

/// The search field's card: one that is empty, one that holds text and one that is disabled.
class SearchFieldCard extends StatefulWidget {
  const SearchFieldCard({super.key});

  @override
  State<SearchFieldCard> createState() => _SearchFieldCardState();
}

class _SearchFieldCardState extends State<SearchFieldCard> {
  final _empty = TextEditingController();
  final _filled = TextEditingController(text: 'Row 4');
  final _disabled = TextEditingController();

  @override
  void dispose() {
    _empty.dispose();
    _filled.dispose();
    _disabled.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AppCard(
      children: [
        const CardHeader('Search field', 'empty, with text, disabled'),
        const MutedCaption('Empty'),
        SoftSearchField(
          controller: _empty,
          label: 'Search rows',
          placeholder: 'Search 10,000 rows',
        ),
        const MutedCaption('With text, the clear button shows'),
        SoftSearchField(controller: _filled, label: 'Search again'),
        const MutedCaption('Disabled'),
        SoftSearchField(
          controller: _disabled,
          label: 'Search off',
          placeholder: 'Search is off',
          enabled: false,
        ),
      ],
    );
  }
}

/// The tab bar's card: the open tab's number, the bar and a button that hides and shows it.
class TabBarCard extends StatefulWidget {
  const TabBarCard({super.key});

  @override
  State<TabBarCard> createState() => _TabBarCardState();
}

class _TabBarCardState extends State<TabBarCard> {
  int _selected = 0;
  bool _hidden = false;

  @override
  Widget build(BuildContext context) {
    return AppCard(
      children: [
        const CardHeader('Tab bar', 'four tabs'),
        // Caption in the default text colour, as the gallery's line (not the muted caption).
        Text(
          ControlsFixtures.openTabText(_selected),
          style: Theme.of(context).textTheme.bodySmall,
        ),
        if (!_hidden)
          SoftTabBar(
            tabs: [for (final (label, icon) in ControlsFixtures.tabBarTabs) (label, icon)],
            selected: _selected,
            onOpen: (index) => setState(() => _selected = index),
          ),
        const MutedCaption('Hidden while the keyboard is up'),
        AppButton('Hide or show the bar', ButtonVariant.filled, () => setState(() => _hidden = !_hidden)),
      ],
    );
  }
}
