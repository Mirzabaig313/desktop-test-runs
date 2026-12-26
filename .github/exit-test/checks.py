"""Checks what the exit test built.

    checks.py no-path <file or folder>.. -- <path>..   nothing names one of the paths, archives read too;
                                                       a `.txt` file stands for the paths in it
    checks.py apk <apk> <library> [<class>..]          the APK holds that library alone, and the classes
    checks.py lock <Cargo.lock>                        each crate of Framebind comes from the registry
"""

import io
import os
import re
import struct
import sys
import tarfile
import zipfile

ENTRY_POINT = b"Java_dev_framebind_host_RustBridge_nativeCreate\0"
MOST_HITS = 20


def fail(text):
    sys.exit(f"error: {text}")


def spellings(path):
    """The ways a program or a text file can write a path."""
    ways = {path}
    drive = re.match(r"^([A-Za-z]):[\\/](.*)$", path)
    if drive:
        rest = re.split(r"[\\/]+", drive.group(2))
        for letter in (drive.group(1).lower(), drive.group(1).upper()):
            for sign in ("/", "\\", "\\\\"):
                ways.add(letter + ":" + sign + sign.join(rest))
        ways.add("/" + drive.group(1).lower() + "/" + "/".join(rest))
    return [way.encode(code) for way in sorted(ways) for code in ("utf-8", "utf-16-le")]


def search(name, data, needles, hits):
    if any(needle in data for needle in needles):
        hits.append(name)
    if data[:4] == b"PK\x03\x04":
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            for entry in archive.namelist():
                search(f"{name}!{entry}", archive.read(entry), needles, hits)
    elif name.endswith((".tar.gz", ".crate")):
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            for entry in archive:
                if entry.isfile():
                    search(f"{name}!{entry.name}", archive.extractfile(entry).read(), needles, hits)


def files_of(place):
    if not os.path.isdir(place):
        yield place
        return
    for folder, _, files in os.walk(place):
        for file in files:
            path = os.path.join(folder, file)
            if os.path.isfile(path) and not os.path.islink(path):
                yield path


def no_path(places, words):
    paths = []
    for word in words:
        if word.endswith(".txt"):
            with open(word, encoding="utf-8") as file:
                paths += file.read().split()
        else:
            paths.append(word)
    needles = [way for path in paths for way in spellings(path)]
    if not needles or min(map(len, needles)) < 6:
        fail("no path to look for, or one so short that anything holds it")
    hits, count = [], 0
    for place in places:
        if not os.path.exists(place):
            fail(f"{place} is not there")
        for path in files_of(place):
            count += 1
            with open(path, "rb") as file:
                search(path, file.read(), needles, hits)
    if hits:
        fail("these name the framework's folder:\n  " + "\n  ".join(hits[:MOST_HITS]))
    print(f"{count} files, none names the framework's folder")


def defined_classes(dex):
    """The descriptors of the classes a dex file defines, not of those it only names."""
    strings, string_ids = struct.unpack_from("<II", dex, 0x38)
    _, type_ids = struct.unpack_from("<II", dex, 0x40)
    classes, class_defs = struct.unpack_from("<II", dex, 0x60)
    found = set()
    for index in range(classes):
        (type_index,) = struct.unpack_from("<I", dex, class_defs + index * 32)
        (string_index,) = struct.unpack_from("<I", dex, type_ids + type_index * 4)
        if string_index >= strings:
            fail("a dex file that cannot be read")
        (start,) = struct.unpack_from("<I", dex, string_ids + string_index * 4)
        while dex[start] & 0x80:  # the text's length, 7 bits in a byte
            start += 1
        start += 1
        found.add(dex[start : dex.index(0, start)].decode("utf-8", "replace"))
    return found


def apk(path, library, classes):
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        libraries = [name for name in names if name.startswith("lib/")]
        if libraries != [f"lib/arm64-v8a/{library}"]:
            fail(f"{path}: lib/ holds {libraries}, expected lib/arm64-v8a/{library} alone")
        if ENTRY_POINT not in archive.read(libraries[0]):
            fail(f"{path}: {library} has no entry point for the host")
        found = set()
        for name in names:
            if re.fullmatch(r"classes\d*\.dex", name):
                found |= defined_classes(archive.read(name))
    for name in classes:
        if "L" + name.replace(".", "/") + ";" not in found:
            fail(f"{path}: no dex file defines {name}")
    print(f"{os.path.getsize(path)} bytes, {libraries[0]}, {len(found)} classes, {len(classes)} asked for")


def lock(path):
    with open(path, encoding="utf-8") as file:
        entries = file.read().split("[[package]]")[1:]
    count = 0
    for entry in entries:
        name = re.search(r'^name = "(.+)"$', entry, re.M).group(1)
        source = re.search(r'^source = "(.+)"$', entry, re.M)
        if not name.startswith("framebind-"):
            continue
        count += 1
        if not source or source.group(1) != "registry+https://github.com/rust-lang/crates.io-index":
            fail(f"{path}: {name} does not come from the registry")
    if not count:
        fail(f"{path}: no crate of Framebind")
    print(f"{count} crates of Framebind, all from the registry")


def main(words):
    if words[0] == "no-path":
        middle = words.index("--")
        no_path(words[1:middle], words[middle + 1 :])
    elif words[0] == "apk":
        apk(words[1], words[2], words[3:])
    elif words[0] == "lock":
        lock(words[1])
    else:
        fail("no-path, apk or lock")


main(sys.argv[1:])
