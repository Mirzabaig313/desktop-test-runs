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

/// How long the Undo snackbar stays (snackbar.rs `SHOW_ACTION_MS`).
const Duration undoSnackbarDuration = Duration(seconds: 10);

/// The List page, the Soft tree (crates/framebind-gallery/src/list.rs): a top bar, a search
/// field, four filter chips and 10,000 rows of 68 dp in a `ListView.builder` with a fixed
/// `itemExtent`. A row is an avatar, a title, a subtitle and a time; a swipe to the right
/// deletes it and the snackbar's Undo puts it back. A long press selects a row, and while any
/// row is selected a tap toggles a row and Back clears the selection before it goes back.
///
/// The model lives in this page's state, so it is made when the page opens and dropped when Back
/// pops it. The page keeps its own `ScaffoldMessenger`, so the snackbar shows in its own scaffold
/// and not in the shell's.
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
      // Back is the page's while a row is selected: it clears the selection, and the next one
      // pops (the bar's arrow goes through `maybePop` and so the same way).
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
                // No scrollbar: a ListView draws none on Android, as the gallery and the twins.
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
      // Rows are keyed by number, so a row (and a swipe in motion in it) moves with its number
      // when one above it is deleted or a filter takes rows out.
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

/// One row: `Dismissible` over a Danger backing, right swipe only, committing past 40% of the
/// width (Flutter's default). The item is removed once the row has slid out, with no resize
/// step. To services the row is one button named by its title alone, with a Delete action, and
/// `compare.sh` finds it by that name (content-desc "Row 3").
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
                  // The avatar's check says the row is selected: no second check at the end.
                  endCheck: false,
                  truncate: true,
                  semanticLabel: rowTitle(id),
                  onTap: () {
                    if (model.selecting) model.toggle(id);
                  },
                  onLongPress: () => model.select(id),
                ),
              ),
              // The line under the row, from the page margin.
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
