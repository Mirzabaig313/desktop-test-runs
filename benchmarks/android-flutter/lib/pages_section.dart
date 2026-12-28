import 'package:material_ui/material_ui.dart';

import 'grouped_list.dart';
import 'list_page.dart';
import 'page_table.dart';
import 'theme.dart';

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

void openList(BuildContext context) {
  Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => const ListPage()));
}

class RoomBelow extends StatelessWidget {
  const RoomBelow({super.key});

  @override
  Widget build(BuildContext context) => const SizedBox(height: Space.l);
}
