import 'package:material_ui/material_ui.dart';

import 'grouped_list.dart';
import 'list_page.dart';
import 'page_table.dart';
import 'theme.dart';

/// The Pages section (the gallery's `pages_section`): one row for each page in the order of the
/// table, with the count 9, shown on Home and on the Pages tab. Each row is one node named by its
/// title alone, which is how `scripts/compare.sh` finds "List". Only List opens a page; the other
/// rows do nothing.
class PagesSection extends StatelessWidget {
  const PagesSection({super.key});

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final tiles = [c.tileBlue, c.tileOrange, c.tilePurple, c.tileIndigo, c.tileGreen];
    return ListSection(
      'Pages',
      count: '${PageTable.rows.length}',
      [
        for (final (index, page) in PageTable.rows.indexed)
          RowSpec(
            page.title,
            subtitle: page.subtitle,
            value: page.value,
            chevron: true,
            leading: Leading.tile,
            leadingWidget: IconTile(page.icon, tiles[index % tiles.length]),
            semanticLabel: page.title,
            onTap: page.title == 'List' ? () => openList(context) : () {},
          ),
      ],
    );
  }
}

/// Pushes the List page on the shown tab's navigator, a new route each time so it opens at the top.
void openList(BuildContext context) {
  Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => const ListPage()));
}

/// The room under the last row, so the page ends a page margin above the screen's edge.
class RoomBelow extends StatelessWidget {
  const RoomBelow({super.key});

  @override
  Widget build(BuildContext context) => const SizedBox(height: Space.l);
}
