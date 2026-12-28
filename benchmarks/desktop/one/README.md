# Dashboard in One

One 3.27.1. The app has no package.json: the `one` binary carries the framework and picks the native parts that belong to it.

```sh
curl -fsSL https://onestack.dev/install.sh -o install.sh   # read it, then:
ONE_VERSION=3.27.1 sh install.sh
one check --target macos && one test
one build --target macos --outdir build-macos              # signed ad hoc, no account needed
build-macos/macos/Dashboard.app/Contents/MacOS/One --rows 1000 --run rest --table virtual   # marks on standard output
```

By hand: the chart (24 boxes), the table's rows and header, and the marks, which `lib/launch.macos.ts` writes with Foundation's `FileHandle`.
