# Lucide icon sources

The SVG files of the 53 icons in `framebind-widgets`, unchanged from Lucide. `scripts/gen-icons.ts`
generates `src/icons/mod.rs` from them.

- Source: <https://github.com/lucide-icons/lucide>, `icons/<name>.svg`
- Release: tag `1.73.0`, commit `55782beff3a0133df79c417eb68f96e8f19e2404`
- `LICENSE` sha256: `b495047bd93a9b06913511076f504daba17d5bbeb3e0650f3bb53a4220329c57`

## Licence

`LICENSE` is Lucide's own file: ISC, and MIT for the icons that Lucide took from Feather. Both ask
that the notice ships with the icons, so keep it beside them. Of the icons here, the file lists these
as Feather's: `arrow-left`, `check`, `chevron-down`, `chevron-left`, `chevron-right`, `chevron-up`,
`download`, `info`, `link`, `lock`, `log-out`, `minus`, `moon`, `plus`, `search`, `trash`, `type`,
`upload` and `x`, and under older names `ellipsis` (`more-horizontal`), `ellipsis-vertical`
(`more-vertical`), `circle-exclamation-point` (`alert-circle`), `triangle-exclamation-point`
(`alert-triangle`) and `panel-left` (`sidebar`).

## Adding an icon

1. Download `icons/<name>.svg` from the commit above into this folder. To take another release,
   replace every file, and change this README and `RELEASE` in the script.
2. Run `bun scripts/gen-icons.ts` from the repository's root. The constant has the icon's name in
   capitals: `file-text` becomes `FILE_TEXT`.
3. Run the tests of `framebind-widgets`. They check that the generated file matches the sources and
   draw every icon.
