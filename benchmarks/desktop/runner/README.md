# Runner

Measures the finished apps on a Mac as `../SPEC.md` says. It builds nothing and needs only the Mac's own `python3`.

```sh
python3 runner.py quick <folder with the zips> <new folder>   # about 6 minutes: 1 run, 1,000 rows, virtual
python3 runner.py full <folder with the zips> <new folder>    # about 51 minutes: 3 runs of the whole matrix
```

**Before the start:** plug the Mac in, with a battery that is not charging, close other programs, and keep the screen unlocked, at 1200 x 832 points or more. Leave the Mac alone until the end: a window opens every few seconds and comes to the front. Ctrl-C stops the run, ends the app and keeps the results so far.

**What it does:** it checks the zips of `apps.json` against `SHA256.txt` beside them (`checksum zip version program`, one line each), unpacks them into a temporary folder and removes that folder at the end. It refuses a locked, sleeping or too small screen; `--anyway` runs all the same and says so in the summary. A run ends after 40 s at the latest (`--limit`), and an app that fails its warm-up stops everything. `--apps Framebind,One` takes only these.

**Results:** `summary.md`, which explains its columns, `raw.tsv` with every run, and `stderr.txt`. Exit code 1 means that a run failed or that the program was stopped.

**Power:** `Whole Mac W` is the machine's own sensor (`energy.py`), read without a password. The summary's head says what the Mac drew before the first run. A virtual Mac has no such sensor, and the column stays empty.

**Tests:** `python3 -m unittest`. They need `swiftc` and open windows.
