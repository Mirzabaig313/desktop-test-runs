import 'package:material_ui/material_ui.dart';

import 'feed_page.dart';
import 'theme.dart';

/// The gallery's transition (scene S7), with the platform's default page transition.
class TransitionPage extends StatelessWidget {
  const TransitionPage({super.key});

  @override
  Widget build(BuildContext context) {
    return FeedPage(
      onOpen: () =>
          Navigator.of(context)
              .push(MaterialPageRoute<void>(builder: (_) => const Scaffold(body: TextPage()))),
    );
  }
}

const _paragraphs = [
  'The first paragraph of the fixture page holds plain sentences of ordinary length. They '
      'wrap at the edge of the column and break only between words, as body text does.',
  'A second paragraph follows with different words, so the atlas holds more than one set of '
      'shapes: numbers such as 1234567890, punctuation, and a few longer words like '
      'configuration and measurement.',
  'The third paragraph is short.',
];

const _repeats = 6;

class TextPage extends StatelessWidget {
  const TextPage({super.key});

  @override
  Widget build(BuildContext context) {
    final body = Theme.of(context).textTheme.bodyLarge;
    return SingleChildScrollView(
      padding: const EdgeInsets.all(Space.l),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: Space.m,
        children: [
          for (var i = 0; i < _paragraphs.length * _repeats; i++)
            Text(_paragraphs[i % _paragraphs.length], style: body),
        ],
      ),
    );
  }
}
