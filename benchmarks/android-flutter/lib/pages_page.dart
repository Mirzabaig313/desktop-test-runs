import 'package:material_ui/material_ui.dart';

import 'large_bar.dart';
import 'pages_section.dart';
import 'theme.dart';

/// The gallery's Pages page.
class PagesPage extends StatelessWidget {
  const PagesPage({super.key});

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const LargeBar('Pages'),
        Expanded(
          child: SingleChildScrollView(
            padding: const EdgeInsets.symmetric(horizontal: Space.l),
            child: const Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: Space.m,
              children: [PagesSection(), RoomBelow()],
            ),
          ),
        ),
      ],
    );
  }
}
