#!/usr/bin/env python3
"""Regenerates the `updates` fixture: a local db where some installed
packages are older than the sync dbs, one is newer (a downgrade, not an
update), one is foreign, and two dependencies are orphans.

Run from anywhere: `python3 tests/fixtures/updates/gen.py`. Output is
deterministic (fixed mtimes), so re-running produces no git diff.
"""
import gzip
import io
import os
import shutil
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))

# name: (local version, reason, depends, sync repo, sync version, desc, url)
PKGS = {
    "ripgrep": ("14.1.1-1", "explicit", ["glibc", "pcre2"], "extra", "15.2.0-1",
                "A search tool that combines the usability of ag with the raw speed of grep",
                "https://github.com/BurntSushi/ripgrep"),
    "eza": ("0.23.5-2", "explicit", ["glibc"], "extra", "0.23.5-2",
            "A modern replacement for ls", "https://github.com/eza-community/eza"),
    "bat": ("0.25.0-2", "explicit", ["less"], "extra", "0.25.0-1",
            "Cat clone with syntax highlighting and git integration",
            "https://github.com/sharkdp/bat"),
    "zoxide": ("0.9.8-1", "explicit", ["glibc"], "extra", "1:0.9.0-1",
               "A smarter cd command", "https://github.com/ajeetdsouza/zoxide"),
    "less": ("1:668-1", "dependency", ["ncurses"], "core", "1:679-1",
             "A terminal based program for viewing text files",
             "https://www.greenwoodsoftware.com/less/"),
    "libgit2": ("1:1.9.0-1", "dependency", ["openssl"], "extra", "1:1.9.0-1",
                "A linkable library for Git", "https://libgit2.org/"),
    "oniguruma": ("6.9.10-1", "dependency", ["glibc"], "extra", "6.9.10-1",
                  "a regular expressions library", "https://github.com/kkos/oniguruma"),
    "yay-bin": ("12.4.2-1", "explicit", ["pacman"], None, None,
                "Yet another yogurt. Pacman wrapper and AUR helper written in go.",
                "https://github.com/Jguer/yay"),
    "fd": (None, None, ["glibc"], "extra", "10.2.0-1",
           "A simple, fast and user-friendly alternative to find",
           "https://github.com/sharkdp/fd"),
}


def block(key, values):
    return "%{}%\n{}\n\n".format(key, "\n".join(values))


def local_desc(name, ver, reason, deps, desc, url):
    out = block("NAME", [name]) + block("VERSION", [ver]) + block("BASE", [name])
    out += block("DESC", [desc]) + block("URL", [url]) + block("ARCH", ["x86_64"])
    out += block("BUILDDATE", ["1780000000"]) + block("INSTALLDATE", ["1781000000"])
    out += block("PACKAGER", ["Fixture <fixture@example.com>"])
    out += block("SIZE", ["1048576"])
    if reason == "dependency":
        out += block("REASON", ["1"])
    out += block("LICENSE", ["MIT"]) + block("VALIDATION", ["pgp"])
    out += block("DEPENDS", deps)
    return out


def sync_desc(name, ver, deps, desc, url):
    out = block("FILENAME", ["{}-{}-x86_64.pkg.tar.zst".format(name, ver.replace(":", "-"))])
    out += block("NAME", [name]) + block("BASE", [name]) + block("VERSION", [ver])
    out += block("DESC", [desc]) + block("CSIZE", ["524288"]) + block("ISIZE", ["1048576"])
    out += block("URL", [url]) + block("LICENSE", ["MIT"]) + block("ARCH", ["x86_64"])
    out += block("BUILDDATE", ["1784000000"])
    out += block("PACKAGER", ["Fixture <fixture@example.com>"])
    out += block("DEPENDS", deps)
    return out


def main():
    local = os.path.join(HERE, "local")
    sync = os.path.join(HERE, "sync")
    shutil.rmtree(local, ignore_errors=True)
    shutil.rmtree(sync, ignore_errors=True)
    os.makedirs(local)
    os.makedirs(sync)

    repos = {}
    for name, (lver, reason, deps, repo, sver, desc, url) in PKGS.items():
        if lver:
            d = os.path.join(local, "{}-{}".format(name, lver))
            os.makedirs(d)
            with open(os.path.join(d, "desc"), "w") as f:
                f.write(local_desc(name, lver, reason, deps, desc, url))
        if repo:
            repos.setdefault(repo, []).append((name, sver, sync_desc(name, sver, deps, desc, url)))

    for repo, pkgs in sorted(repos.items()):
        raw = io.BytesIO()
        with tarfile.open(fileobj=raw, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for name, ver, text in sorted(pkgs):
                data = text.encode()
                info = tarfile.TarInfo("{}-{}/desc".format(name, ver))
                info.size = len(data)
                info.mtime = 0
                tar.addfile(info, io.BytesIO(data))
        with open(os.path.join(sync, repo + ".db"), "wb") as f:
            with gzip.GzipFile(filename=repo + ".db", mode="wb", fileobj=f, mtime=0) as gz:
                gz.write(raw.getvalue())


if __name__ == "__main__":
    main()
