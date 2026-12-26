import 'package:material_ui/material_ui.dart';

import 'feed_page.dart';
import 'theme.dart';

/// A transition (crates/framebind-gallery/src/scene_set/transition.rs, scene S7): the Feed page
/// as the root of the app's `Navigator`, each card's "Open" pushing the text page with
/// `MaterialPageRoute`'s default transition. The system's Back pops it; Back on the feed leaves
/// the app.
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

/// Fixed fixture paragraphs, the gallery's (scene_set/text_page.rs), repeated down the page.
const _paragraphs = [
  'The first paragraph of the fixture page holds plain sentences of ordinary length. They '
      'wrap at the edge of the column and break only between words, as body text does.',
  'A second paragraph follows with different words, so the atlas holds more than one set of '
      'shapes: numbers such as 1234567890, punctuation, and a few longer words like '
      'configuration and measurement.',
  'The third paragraph is short.',
];

/// How many times the paragraphs repeat: past the screen, as the gallery's page.
const _repeats = 6;

/// The text page (scene S4's page): Body paragraphs, 12 dp apart, 16 dp padding, at its top. A
/// `SingleChildScrollView` with a `Column`, as an article page is written; it builds all 18
/// paragraphs, as the gallery does.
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
