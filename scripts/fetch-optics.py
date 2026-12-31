#!/usr/bin/env python3
"""Stage one verified Optics archive and emit a Cargo directory source."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import tomllib


def stage(archive, dest, workspace):
    pin = workspace["dependencies"]["optics-build"]
    tag = "v" + pin["version"].removeprefix("=")
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != workspace["metadata"]["optics"]["sha256"]:
            raise SystemExit(f"Optics {tag} archive checksum mismatch")
    dest.mkdir(parents=True)
    subprocess.run(["tar", "-xJf", archive, "--strip-components=1", "-C", dest], check=True)
    manifest = json.loads((dest / "libs/gfx/generated/manifest.json").read_text())
    if "v" + manifest["version"] != tag:
        raise SystemExit(f"Expected Optics {tag}, got {manifest['version']}")
    crates = dest / "crates"
    for package in crates.glob("*/Cargo.toml"):
        if not (package.parent / ".cargo-checksum.json").is_file():
            raise SystemExit(f"Missing Cargo checksums for {package.parent.name}")
    (dest / "source.toml").write_text(f"""[source.optics]
git = "{pin['git']}"
rev = "{pin['rev']}"
replace-with = "optics-archive"

[source.optics-archive]
directory = {json.dumps(str(crates.resolve()), ensure_ascii=False)}
""")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dest", type=Path, help="new extraction directory")
    parser.add_argument("--archive", type=Path, help="use an already downloaded archive offline")
    args = parser.parse_args()
    workspace = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]
    if args.archive:
        stage(args.archive, args.dest, workspace)
        return
    pin = workspace["dependencies"]["optics-build"]
    tag = "v" + pin["version"].removeprefix("=")
    url = f"{pin['git']}/releases/download/{tag}/optics-{tag.removeprefix('v')}.tar.xz"
    with tempfile.TemporaryDirectory() as temp:
        archive = Path(temp) / "optics.tar.xz"
        subprocess.run(["curl", "-fsSL", "--retry", "3", "--max-time", "120", "-o", archive, url], check=True)
        stage(archive, args.dest, workspace)


if __name__ == "__main__":
    main()
