#!/usr/bin/env python3
"""Build a locked native Linux release without Slang or local Cargo overrides."""

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tomllib


def build_sdk(source, build, options, env):
    if not (build / "build.ninja").exists():
        subprocess.run(["meson", "setup", build, source, "--buildtype=release",
                        "--wrap-mode=nodownload", "-Ddefault_library=static", *options],
                       env=env, stdout=sys.stderr, check=True)
    subprocess.run(["meson", "compile", "-C", build], env=env, stdout=sys.stderr, check=True)


def prepare(args):
    local = Path(".cargo/config.toml")
    patches = tomllib.loads(local.read_text()).get("patch", {}) if local.is_file() else {}
    if any(f"https://github.com/formastack/{sdk}" in patches for sdk in ("portico", "optics")):
        sys.exit("Local Cargo patches are active. Use cargo build for development "
                 "or run this script in a checkout with the published lockfile.")
    manifest = tomllib.loads(Path("Cargo.toml").read_text())
    digest = manifest["workspace"]["metadata"]["optics"]["sha256"]
    # Cargo needs to create and own its target directory. Keep verified
    # native sources available for offline rebuilds after cargo clean.
    root = Path.cwd() / ".wavora-sdk"
    optics = root / f"optics-{digest[:16]}"
    stage = [sys.executable, "scripts/fetch-optics.py", optics]
    if args.archive:
        stage.extend(["--archive", args.archive])
    if args.offline:
        stage.append("--offline")
    source = Path(subprocess.check_output(stage, text=True).strip())
    metadata = json.loads(subprocess.check_output([
        "cargo", "--config", source, "metadata", "--format-version=1",
        "--frozen" if args.offline else "--locked",
    ]))
    packages = metadata["packages"]
    bindings = [p for p in packages if p["name"].startswith("optics-")]
    if len(bindings) != 3 or not all(Path(p["manifest_path"]).is_relative_to(optics / "crates")
                                     for p in bindings):
        sys.exit("Expected all Optics packages from the verified archive")
    components = [p for p in packages if p["name"].startswith("portico-")]
    sources = {p["source"] for p in components}
    apps = [p for p in components if p["name"] == "portico-app"]
    if (len(sources) != 1 or len(apps) != 1 or
            not (apps[0]["source"] or "").startswith("git+https://github.com/formastack/portico?tag=")):
        sys.exit("Release builds require all Portico packages from the same locked Git tag")
    app = apps[0]

    # Build each static SDK once and point every binding at the same output.
    portico = Path(app["manifest_path"]).parents[2]
    settings = {key: os.environ.get(key) for key in (
        "CC", "CC_LD", "CFLAGS", "CPPFLAGS", "LDFLAGS", "AR",
        "PKG_CONFIG", "PKG_CONFIG_PATH", "PKG_CONFIG_LIBDIR", "PKG_CONFIG_SYSROOT_DIR",
    )}
    inputs = [digest, str(optics), str(portico), app["source"], os.uname().machine, settings]
    key = hashlib.sha256(json.dumps(inputs).encode()).hexdigest()[:16]
    cache = root / key
    cache.mkdir(exist_ok=True)
    config = cache / "release.toml"
    with (cache / "setup.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        gfx = cache / "optics"
        ui = cache / "portico"
        build_sdk(optics, gfx, ["-Dshader_mode=precompiled"], os.environ)
        search = [str(gfx / "meson-uninstalled")]
        if os.getenv("PKG_CONFIG_PATH"):
            search.append(os.environ["PKG_CONFIG_PATH"])
        build_sdk(portico, ui, ["-Drender=enabled", "-Dui=true", "-Daudio=disabled",
                                "-Dgamepad=disabled"],
                  dict(os.environ, PKG_CONFIG_PATH=os.pathsep.join(search)))
        contents = source.read_text() + "\n[env]\n"
        for name, path in [("OPTICS_BUILD_DIR", gfx), ("PORTICO_BUILD_DIR", ui)]:
            contents += f'{name} = {{ value = {json.dumps(str(path), ensure_ascii=False)}, force = true }}\n'
        if not config.exists() or config.read_text() != contents:
            temporary = config.with_suffix(".tmp")
            temporary.write_text(contents)
            temporary.replace(config)
    return config


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, help="local Optics source release")
    parser.add_argument("--offline", action="store_true", help="only use cached dependencies")
    parser.add_argument("--prepare-only", action="store_true", help="print the Cargo config path and stop")
    args = parser.parse_args()
    if args.archive:
        args.archive = args.archive.resolve()
    args.offline |= os.getenv("CARGO_NET_OFFLINE", "").lower() in ("true", "1")
    os.chdir(Path(__file__).resolve().parents[1])
    try:
        config = prepare(args)
        if args.prepare_only:
            print(config)
        else:
            subprocess.run(["cargo", "--config", config, "build", "--release", "--workspace",
                            "--frozen"], check=True)
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
