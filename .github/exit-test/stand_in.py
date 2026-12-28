"""Makes the folder that stands in for crates.io, from the packages `cargo package` wrote.

It is a directory source of cargo: one folder for each crate, with a `.cargo-checksum.json`. Beside the
published crates it holds the crates of others that they need, at the newest versions their manifests
allow, since a new app has no lock and takes those.

    stand_in.py published <tree>                      the crates made to be published, one on a line
    stand_in.py closure <tree> <suffix> [<suffix>..]  those whose name ends so, and what they need
    stand_in.py packages <tree>                       the folder with their packages
    stand_in.py make <tree> <folder>                  writes <folder> from those packages
"""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile


def fail(text):
    sys.exit(f"error: {text}")


def read(*parts):
    with open(os.path.join(*parts), encoding="utf-8") as file:
        return file.read()


def metadata(tree):
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"],
        cwd=tree, check=True, stdout=subprocess.PIPE,
    ).stdout
    return json.loads(out)


def package_folder(tree):
    """Where `cargo package` writes, also with a target folder of the machine's own."""
    return os.path.join(metadata(tree)["target_directory"], "package")


def packages(tree):
    """The workspace's crates that carry no `publish = false`, by name."""
    return {p["name"]: p for p in metadata(tree)["packages"] if p["publish"] is None}


def published(tree):
    """The same, after a comparison with the list a reader is given."""
    found = packages(tree)
    section = read(tree, "PACKAGES.md").split("\n## Crates (crates.io)\n")[1].split("\n## ")[0]
    listed = set(re.findall(r"^\| `([a-z0-9-]+)` \|", section, re.M))
    if listed != set(found):
        fail(f"PACKAGES.md and the manifests differ: {sorted(listed ^ set(found))}")
    if re.search(r"^\[patch", read(tree, "Cargo.toml"), re.M):
        fail("the workspace has a [patch] section, which no published package carries")
    return found


def closure(tree, suffixes):
    found = published(tree)
    wanted = [name for name in found if name.endswith(tuple(suffixes))]
    if not wanted:
        fail(f"no published crate ends in {suffixes}")
    seen = set()
    while wanted:
        name = wanted.pop()
        if name in seen:
            continue
        seen.add(name)
        for need in found[name]["dependencies"]:
            # A path-only dev-dependency has the version `*` and is left out of a package.
            if need["name"] in found and not (need["kind"] == "dev" and need["req"] == "*"):
                wanted.append(need["name"])
    return sorted(seen)


def vendor(manifest, folder, *options):
    subprocess.run(
        ["cargo", "vendor", "--quiet", "--versioned-dirs", "--manifest-path", manifest, *options, folder],
        check=True, stdout=subprocess.DEVNULL,
    )


def merge(source, target):
    for name in sorted(os.listdir(source)):
        place = os.path.join(target, name)
        if not os.path.exists(place):
            shutil.move(os.path.join(source, name), place)


def write_project(folder, rust_version, dependencies):
    os.makedirs(os.path.join(folder, "src"))
    with open(os.path.join(folder, "src", "lib.rs"), "w", encoding="utf-8"):
        pass
    manifest = os.path.join(folder, "Cargo.toml")
    with open(manifest, "w", encoding="utf-8") as file:
        # The resolver and the Rust version of a new app decide which versions it takes.
        file.write(
            '[workspace]\nresolver = "3"\n\n[package]\nname = "stand-in"\nversion = "0.0.0"\n'
            f'edition = "2024"\nrust-version = "{rust_version}"\npublish = false\n\n[dependencies]\n'
            + "".join(f"{name} = {value}\n" for name, value in dependencies)
        )
    return manifest


def others(tree, found, target, work):
    """The crates that are not Framebind's: for an app, and for the cargo-ndk `doctor --fix` installs."""
    rust_version = re.search(r'^rust-version = "([0-9.]+)"$', read(tree, "Cargo.toml"), re.M).group(1)
    paths = [
        (name, "{ path = " + json.dumps(os.path.dirname(p["manifest_path"])) + " }")
        for name, p in sorted(found.items())
        # The tool is a program with no dependency.
        if name != "framebind-cli"
    ]
    for_app = os.path.join(work, "for-app")
    vendor(write_project(os.path.join(work, "app"), rust_version, paths), for_app)
    merge(for_app, target)

    pins = read(tree, "crates", "framebind-cli", "src", "pins", "mod.rs")
    ndk = re.search(r'CARGO_NDK_VERSION: &str = "([0-9.]+)";', pins).group(1)
    project = write_project(os.path.join(work, "ndk"), rust_version, [("cargo-ndk", f'"={ndk}"')])
    vendor(project, os.path.join(work, "ndk-new"))
    # `cargo install --locked` takes the versions of the program's own lock.
    program = os.path.join(work, "cargo-ndk")
    shutil.copytree(os.path.join(work, "ndk-new", f"cargo-ndk-{ndk}"), program)
    vendor(os.path.join(program, "Cargo.toml"), os.path.join(work, "ndk-locked"), "--locked")
    shutil.move(os.path.join(work, "ndk-new", f"cargo-ndk-{ndk}"), target)
    merge(os.path.join(work, "ndk-locked"), target)


def unpack(crate, target):
    """One package as a folder of the source, with the hash of each file and of the package."""
    name = os.path.basename(crate).removesuffix(".crate")
    with tarfile.open(crate, "r:gz") as archive:
        archive.extractall(target, filter="data")
    folder = os.path.join(target, name)
    hashes = {}
    for place, _, files in os.walk(folder):
        for file in files:
            path = os.path.join(place, file)
            with open(path, "rb") as data:
                digest = hashlib.sha256(data.read()).hexdigest()
            hashes[os.path.relpath(path, folder).replace(os.sep, "/")] = digest
    with open(crate, "rb") as data:
        package = hashlib.sha256(data.read()).hexdigest()
    with open(os.path.join(folder, ".cargo-checksum.json"), "w", encoding="utf-8") as file:
        json.dump({"files": hashes, "package": package}, file)


def make(tree, target):
    found = published(tree)
    packed = package_folder(tree)
    os.makedirs(target)
    with tempfile.TemporaryDirectory() as work:
        others(tree, found, target, work)
    strangers = [name for name in os.listdir(target) if name.startswith("framebind-")]
    if strangers:
        fail(f"crates.io already has {strangers}")
    for name, package in sorted(found.items()):
        crate = os.path.join(packed, f"{name}-{package['version']}.crate")
        size = os.path.getsize(crate)
        # crates.io takes 10 MB at most.
        if size > 10 * 1000 * 1000:
            fail(f"{name}: the package has {size} bytes, more than crates.io takes")
        print(f"{size:>9}  {name}-{package['version']}.crate")
        unpack(crate, target)
    print(f"{len(found)} crates of Framebind, {len(os.listdir(target)) - len(found)} of others")


def main(words):
    tree = os.path.abspath(words[1])
    if words[0] == "published":
        print("\n".join(sorted(published(tree))))
    elif words[0] == "closure":
        print("\n".join(closure(tree, words[2:])))
    elif words[0] == "packages":
        print(package_folder(tree))
    elif words[0] == "make":
        make(tree, os.path.abspath(words[2]))
    else:
        fail("published, closure, packages or make")


main(sys.argv[1:])
