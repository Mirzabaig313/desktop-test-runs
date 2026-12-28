import 'package:material_ui/material_ui.dart';

import 'large_bar.dart';
import 'theme.dart';

/// The Fields and Lab tabs are not built here.
class PlaceholderPage extends StatelessWidget {
  const PlaceholderPage(this.title, {super.key});

  final String title;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LargeBar(title),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: Space.l),
          child: Text(
            'This page is not built in the Flutter twin.',
            style: Theme.of(context).textTheme.bodySmall?.copyWith(
              color: AppColors.of(context).onSurfaceMuted,
            ),
          ),
        ),
      ],
    );
  }
}
