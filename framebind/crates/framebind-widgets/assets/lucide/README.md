# Lucide icon sources

The SVG sources of the icons `framebind-widgets` bundles (`src/icons/mod.rs`, generated from these files
by `scripts/gen-icons.ts`), unchanged from Lucide's repository.

- Source: <https://github.com/lucide-icons/lucide>, `icons/<name>.svg`
- Release: tag `1.73.0`, commit `55782beff3a0133df79c417eb68f96e8f19e2404`
- `LICENSE` sha256: `b495047bd93a9b06913511076f504daba17d5bbeb3e0650f3bb53a4220329c57`
- Fetched 2026-11-14 as raw files at that commit
  (`https://raw.githubusercontent.com/lucide-icons/lucide/<commit>/icons/<name>.svg`), with the
  repository's `LICENSE`.
- Licence: ISC, in `LICENSE` here (Lucide's own file, copied unchanged). The icons Lucide took
  from Feather are under Feather's MIT licence, whose text the same file carries; of the ones
  here, those are `arrow-left`, `check`, `chevron-down`, `chevron-left`, `chevron-right`,
  `chevron-up`, `download`, `info`, `link`, `lock`, `log-out`, `minus`, `moon`, `plus`, `search`,
  `upload` and `x`, and under Lucide's newer names `trash` (Feather's `trash` and `trash-2`),
  `ellipsis` and `ellipsis-vertical` (`more-horizontal`, `more-vertical`),
  `circle-exclamation-point` (`alert-circle`) and `triangle-exclamation-point`
  (`alert-triangle`). Both licences ask that the notice ship with the icons: keep `LICENSE`
  beside them.

## The set

Forty icons for the first widgets and app screens (spec
`docs/specs/2026-11-13-components-plugins-design.md`, §5.4 and §8). Seven names in the plan were
renamed in Lucide 1.x and are bundled under their current names (Lucide keeps the old ones as
deprecated aliases):

| Asked for        | Lucide 1.73.0                |
| ---------------- | ---------------------------- |
| `trash-2`        | `trash`                      |
| `more-vertical`  | `ellipsis-vertical`          |
| `more-horizontal`| `ellipsis`                   |
| `unlock`         | `lock-open`                  |
| `triangle-alert` | `triangle-exclamation-point` |
| `circle-alert`   | `circle-exclamation-point`   |
| `filter`         | `funnel`                     |

Twelve more on 2026-12-09 for the gallery redesign's mock-ups (plan
`docs/plans/2026-12-09-gallery-redesign.md`, task 3; the maintainer's yes, decision M14), fetched
from the same commit, each under its own 1.73.0 name (none was renamed): `house`, `layout-grid`,
`text-cursor-input`, `flask-conical`, `list`, `hand`, `audio-waveform`, `type`, `plug`,
`sliders-horizontal`, `layers` and `panel-left` (the last approved on 2026-12-08 for the sidebar
toggle). That makes fifty-two. The SVG files are unchanged. Which of these twelve Lucide took from Feather
(`layers`, `list`, `type` and `sliders-horizontal` may be) is not checked here; `LICENSE` carries both
licences, so the notice ships either way.

One more on 2026-12-19 for the gallery's Images page (images plan, task E5-20):
`image`, fetched from the same commit, unchanged. Its contributors list Feather's author first, so it
is one of the icons Lucide took from Feather (Feather's `image`), under Feather's MIT licence, which
`LICENSE` carries. That makes fifty-three.

## Adding an icon

1. Download `icons/<name>.svg` from the same commit into this folder (another release: update
   every file, this README and `RELEASE` in the script together).
2. From `framebind/`, run `bun scripts/gen-icons.ts`. It writes `src/icons/mod.rs`; the constant is
   the name in capitals (`file-text` is `FILE_TEXT`).
3. Run the `framebind-widgets` tests: `icons_rs_is_up_to_date` checks the file matches the sources
   and the script, and `every_bundled_icon_parses_and_has_coverage` draws every icon.
