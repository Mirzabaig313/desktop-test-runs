#!/usr/bin/env python3
"""An app without a window for the runner's tests: fake_app.py <behaviour> [number]."""

import mmap
import os
import subprocess
import sys
import time


def say(mark):
    print(mark, flush=True)


def burn(seconds):
    end = time.process_time() + seconds
    while time.process_time() < end:
        pass


def hold(megabytes):
    """Memory of its own that goes back to the system at `close`."""
    held = mmap.mmap(-1, max(1, megabytes) << 20)
    # Made once: new random bytes for each megabyte would be processor time of their own.
    block = os.urandom(1 << 20)
    for _ in range(megabytes):
        held.write(block)
    return held


def main():
    behaviour = sys.argv[1]
    number = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    if behaviour == "worker":
        held = hold(number)
        burn(0.4)
        time.sleep(1.2)
        held.close()
        return 0
    if behaviour == "orphan":
        # Its own child goes on, and launchd becomes the parent.
        subprocess.Popen([sys.executable, __file__, "worker", str(number)])
        return 0
    say("a line of the framework's own")
    if behaviour == "crash":
        os.abort()
    if behaviour == "hang":
        time.sleep(60)
    time.sleep(0.3)
    say("first-frame")
    say("end" if behaviour == "wrong-order" else "begin")
    if behaviour in ("child", "helper"):
        start = "worker" if behaviour == "child" else "orphan"
        subprocess.Popen([sys.executable, __file__, start, str(number)])
        time.sleep(1.0)
    else:
        held = hold(number)
        burn(0.4)
        time.sleep(0.2)
        held.close()
    say("end")
    if behaviour == "quick":
        os._exit(0)
    time.sleep(60 if behaviour == "stay" else 0.3)
    return 3 if behaviour == "code" else 0


if __name__ == "__main__":
    sys.exit(main())
