import 'package:flutter/semantics.dart';
import 'package:material_ui/material_ui.dart';

import 'avatar.dart';
import 'control_tokens.dart';
import 'grouped_list.dart';
import 'list_model.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'search_field.dart';
import 'soft_chip.dart';
import 'theme.dart';

const Duration undoSnackbarDuration = Duration(seconds: 10);

class ListPage extends StatefulWidget {
  const ListPage({super.key});

  @override
  State<ListPage> createState() => _ListPageState();
}

class _ListPageState extends State<ListPage> {
  final ListModel _model = ListModel();
  final TextEditingController _search = TextEditingController();

  @override
  void dispose() {
    _model.dispose();
    _search.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: _model,
      builder: (context, _) => PopScope(
        canPop: !_model.selecting,
        onPopInvokedWithResult: (didPop, _) {
          if (!didPop) _model.clearSelection();
        },
        child: ScaffoldMessenger(
          child: Scaffold(
            appBar: _bar(context),
            body: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: Space.l, vertical: Space.xs),
                  child: SoftSearchField(
                    controller: _search,
                    label: 'Search rows',
                    placeholder: 'Search 10,000 rows',
                    onChanged: _model.setQuery,
                  ),
                ),
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: Space.m),
                  child: ChipRow(
                    label: 'Filter',
                    chips: [
                      for (final (index, filter) in Filter.values.indexed)
                        SoftChip(
                          filter.label,
                          selected: _model.filter == filter,
                          onTap: () => _model.chooseFilter(index),
                        ),
                    ],
                  ),
                ),
                Expanded(child: _Rows(_model)),
              ],
            ),
          ),
        ),
      ),
    );
  }

  PreferredSizeWidget _bar(BuildContext context) {
    final c = AppColors.of(context);
    return AppBar(
      backgroundColor: Colors.transparent,
      surfaceTintColor: Colors.transparent,
      scrolledUnderElevation: 0,
      automaticallyImplyLeading: false,
      leading: IconButton(
        tooltip: 'Back',
        icon: LucideIcon(Lucide.arrowLeft, size: TopBarTokens.icon, color: c.primary),
        onPressed: () => Navigator.of(context).maybePop(),
      ),
      title: Text('List', style: Theme.of(context).textTheme.titleMedium),
    );
  }
}

class _Rows extends StatelessWidget {
  const _Rows(this.model);

  final ListModel model;

  @override
  Widget build(BuildContext context) {
    return ListView.builder(
      itemExtent: ListTokens.twoLineHeight,
      itemCount: model.visibleLength,
      findChildIndexCallback: (key) {
        final index = model.visibleIndexOf((key as ValueKey<int>).value);
        return index < 0 ? null : index;
      },
      itemBuilder: (context, index) {
        final id = model.visibleAt(index)!;
        return _Row(model, id, key: ValueKey(id));
      },
    );
  }
}

class _Row extends StatelessWidget {
  const _Row(this.model, this.id, {super.key});

  final ListModel model;
  final int id;

  void _delete(BuildContext context) {
    if (!model.delete(id)) return;
    final messenger = ScaffoldMessenger.of(context);
    messenger
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: Text('Row $id deleted'),
          duration: undoSnackbarDuration,
          persist: false,
          action: SnackBarAction(label: 'Undo', onPressed: () => model.restore(id)),
        ),
      );
  }

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final selected = model.isSelected(id);
    return Dismissible(
      key: ValueKey(id),
      direction: DismissDirection.startToEnd,
      resizeDuration: null,
      background: ColoredBox(color: c.danger),
      onDismissed: (_) => _delete(context),
      child: Semantics(
        customSemanticsActions: {
          const CustomSemanticsAction(label: 'Delete'): () => _delete(context),
        },
        child: Material(
          color: c.background,
          child: Stack(
            children: [
              SoftRow(
                RowSpec(
                  rowTitle(id),
                  subtitle: rowSubtitle(id),
                  value: rowTime(id),
                  leading: Leading.avatar,
                  leadingWidget: Avatar(rowInitials(id), selected: selected),
                  selected: selected,
                  endCheck: false,
                  truncate: true,
                  semanticLabel: rowTitle(id),
                  onTap: () {
                    if (model.selecting) model.toggle(id);
                  },
                  onLongPress: () => model.select(id),
                ),
              ),
              Positioned(
                left: Space.l,
                right: 0,
                bottom: 0,
                child: ExcludeSemantics(child: Container(height: 1, color: c.separator)),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
