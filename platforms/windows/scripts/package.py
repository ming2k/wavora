"""Create and verify a relocatable MSYS2 payload, ZIP and Inno Setup installer."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import urllib.request
import zipfile

WINDOWS = Path(__file__).resolve().parents[1]
ROOT = WINDOWS.parents[1]
OUT = ROOT / "dist/windows"
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
PREFIX = Path(sys.prefix)
ARCH = os.environ.get("WAVORA_PACKAGE_ARCH")
MACHINES = {"x64": 0x8664, "arm64": 0xAA64}
NAME = f"Wavora-{VERSION}-{ARCH}"
ZIP = NAME + "-Portable.zip"
SETUP = NAME + "-Setup.exe"
PLUGIN_DIR = Path("lib/gstreamer-1.0")
PLUGINS = ("app", "coreelements", "audioconvert", "audioresample", "volume",
           "audiotestsrc", "wasapi", "wasapi2", "directsound")
LANG_URL = ("https://raw.githubusercontent.com/jrsoftware/issrc/is-6_5_4/"
            "Files/Languages/Unofficial/ChineseSimplified.isl")
LANG_HASH = "fc1dbf303559cfefd47cf59eec7f1ad1c5fc6266ef8fa64569c13bc754adfeb4"


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def put(src, dst):
    dst.parent.mkdir(exist_ok=True, parents=True)
    shutil.copyfile(src, dst)


def check_architecture(root, arch):
    """Check the PE machine field for the player, scanner, plugins and DLLs."""
    for image in root.rglob("*"):
        if image.suffix.lower() not in (".exe", ".dll"):
            continue
        with image.open("rb") as stream:
            header = stream.read(64)
            if len(header) != 64 or header[:2] != b"MZ":
                sys.exit(f"Invalid DOS header in {image}")
            stream.seek(int.from_bytes(header[60:64], "little"))
            pe = stream.read(6)
            if len(pe) != 6 or pe[:4] != b"PE\0\0":
                sys.exit(f"Invalid PE header in {image}")
            machine = int.from_bytes(pe[4:], "little")
            if machine != MACHINES[arch]:
                sys.exit(f"Expected {arch} in {image}, found machine {machine:#x}")


def imports(images):
    # Run in batches to avoid starting one objdump process per DLL.
    result = subprocess.run([PREFIX / "bin/objdump.exe", "-p", *images],
                            check=True, stdout=subprocess.PIPE)
    return {s.decode("ascii").lower() for s in re.findall(rb"DLL Name:\s+([^\s]+)", result.stdout)}


def stage(root):
    release = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release"
    paths = [Path(os.environ[key]) for key in ("OPTICS_BUILD_DIR", "PORTICO_BUILD_DIR")]
    sdk = {dll.name.lower(): dll for path in paths for dll in path.glob("libs/*/*.dll")}
    exe = root / "bin/wavora.exe"
    put(release / exe.name, exe)
    scanner = Path("libexec/gstreamer-1.0/gst-plugin-scanner.exe")
    # Scanner subprocesses must resolve DLLs from their own directory even
    # when Explorer launches the application with a clean PATH.
    scanner_exe = exe.parent / scanner.name
    put(PREFIX / scanner, scanner_exe)
    plugins = [PLUGIN_DIR / f"libgst{name}.dll" for name in PLUGINS]
    for path in plugins:
        put(PREFIX / path, root / path)
    pending = [exe, scanner_exe, *(root / p for p in plugins)]
    seen = set()
    bundled = {*plugins, scanner}
    while pending:
        deps = imports(pending) - seen
        seen.update(deps)
        pending = []
        for name in sorted(deps):
            if name.startswith(("api-ms-", "ext-ms-")):
                continue
            if name.startswith("msys-") or Path(name).name != name:
                sys.exit(f"Invalid native dependency: {name}")
            if (Path(os.environ["SystemRoot"]) / "System32" / name).is_file():
                continue
            src = sdk.get(name, PREFIX / "bin" / name)
            if not src.is_file():
                sys.exit(f"Missing runtime dependency: {name}")
            if name not in sdk:
                bundled.add(src.relative_to(PREFIX))
            dst = exe.parent / src.name
            put(src, dst)
            pending.append(dst)
    share = root / "share"
    shutil.copytree(ROOT / "assets/fonts", share / "wavora/fonts")
    for crate, base in (("wavora", ROOT), ("optics", paths[0].parent), ("portico", paths[1].parent)):
        put(base / "LICENSE", share / "licenses" / crate / "LICENSE")
    notices(share, bundled)
    return exe


def notices(share, bundled):
    """Record exact package owners. Missing file provenance is a packaging error."""
    wanted = {f"{PREFIX.name}/{p.as_posix()}".lower() for p in bundled}
    owners = {}
    for db in (PREFIX.parent / "var/lib/pacman/local").glob(os.environ["MINGW_PACKAGE_PREFIX"] + "-*"):
        if not (db / "files").is_file():
            continue
        files = (db / "files").read_text(encoding="utf8").splitlines()
        matches = wanted.intersection(f.lower() for f in files)
        if not matches:
            continue
        desc = (db / "desc").read_text(encoding="utf8")
        info = dict(re.findall(r"%(\w+)%\n(.*?)\n\n", desc, re.S))
        owners[db.name] = dict(files=sorted(matches), license=info.get("LICENSE"), url=info.get("URL"))
        for f in files:
            if f.startswith(f"{PREFIX.name}/share/licenses/") and not f.endswith("/"):
                put(PREFIX.parent / f, share / "licenses" / db.name / Path(f).name)
        wanted.difference_update(matches)
    if wanted:
        sys.exit(f"No MSYS2 package owner for {sorted(wanted)}")
    metadata = subprocess.check_output(
        ["cargo", "--config", ".cargo/local.toml.example", "metadata", "--locked", "--offline",
         "--filter-platform", os.environ["WAVORA_RUST_HOST"], "--format-version", "1"], cwd=ROOT)
    crates = {}
    for pkg in json.loads(metadata)["packages"]:
        if not pkg["source"]:
            continue
        name = pkg["name"] + "-" + pkg["version"]
        crates[name] = dict(license=pkg["license"], url=pkg["repository"])
        for f in Path(pkg["manifest_path"]).parent.iterdir():
            if f.is_file() and f.name.upper().startswith(("LICENSE", "COPYING", "NOTICE")):
                put(f, share / "licenses/rust" / name / f.name)
    (share / "licenses/dependencies.json").write_text(
        json.dumps(dict(msys2=owners, cargo=crates), indent=2, sort_keys=True), encoding="utf8")


def probe(exe, tmp):
    # Never inherit the build environment's GStreamer registry, plugin or DLL paths.
    env = {k: v for k, v in os.environ.items() if not k.startswith(("GST_", "WAVORA_", "OPTICS_"))}
    env.update(PATH=str(Path(env["SYSTEMROOT"]) / "System32"),
               GST_REGISTRY_1_0=str(tmp / "registry.bin"), WAVORA_SANDBOX=str(tmp))
    env["OPTICS_GFX_D3D12_WARP"] = "1"
    for arg in ("--version", "--check-runtime", "--check-graphics"):
        check = subprocess.run([exe, arg], cwd=tmp, env=env, capture_output=True, timeout=45)
        output = (check.stdout + check.stderr).decode(errors="replace").strip()
        print(arg, output, flush=True)
        if check.returncode or (arg == "--version" and output != "wavora " + VERSION):
            sys.exit(f"Packaged runtime probe failed: {arg} ({check.returncode:#x})")


def association_lines():
    source = (ROOT / "crates/wavora-media/src/library.rs").read_text(encoding="utf8")
    declaration = source.split("pub const SUPPORTED_AUDIO_EXTENSIONS:", 1)[1].split(";", 1)[0]
    exts = re.findall(r'"([a-z0-9]+)"', declaration)
    if not exts:
        sys.exit("Missing media extension list")
    lines = []
    for ext in exts:
        lines += [
            f'Root: HKCU; Subkey: "Software\\Classes\\.{ext}\\OpenWithProgids"; '
            'ValueType: string; ValueName: "com.hihusky.wavora.Audio"; ValueData: ""; Flags: uninsdeletevalue',
            'Root: HKCU; Subkey: "Software\\Wavora\\Capabilities\\FileAssociations"; '
            f'ValueType: string; ValueName: ".{ext}"; ValueData: "com.hihusky.wavora.Audio"',
        ]
    # Register only our own verbs. Do not replace the user's default player.
    for target in ["Directory", *(f"SystemFileAssociations\\.{ext}" for ext in exts)]:
        for verb in ("Play", "Enqueue"):
            key = f"Software\\Classes\\{target}\\shell\\Wavora.{verb}"
            prefix = f'Root: HKCU; Subkey: "{key}"; ValueType: string; '
            lines += [
                prefix + f'ValueData: "{{cm:Wavora{verb}}}"; Flags: uninsdeletekey',
                prefix + 'ValueName: "Icon"; ValueData: """{app}\\bin\\wavora.exe"",0"',
                prefix + 'ValueName: "NeverDefault"; ValueData: ""',
                prefix + 'ValueName: "MultiSelectModel"; ValueData: "Player"',
                f'Root: HKCU; Subkey: "{key}\\command"; ValueType: string; '
                f'ValueData: """{{app}}\\bin\\wavora.exe"" --{verb.lower()} ""%1"""',
            ]
    return lines


def installer(root, output, tmp, signer):
    lines = association_lines()
    registry = tmp / "associations.iss"
    registry.write_text("\n".join(lines) + "\n", encoding="ascii")
    chinese = tmp.parent / "ChineseSimplified.isl"
    if not chinese.is_file():
        with urllib.request.urlopen(LANG_URL, timeout=30) as response:
            data = response.read()
        if hashlib.sha256(data).hexdigest() != LANG_HASH:
            sys.exit("Installer translation digest mismatch")
        chinese.write_bytes(data)
    if digest(chinese) != LANG_HASH:
        sys.exit("Invalid cached installer translation")
    compiler = os.getenv("ISCC") or shutil.which("iscc") or next(
        (p for key in ("LOCALAPPDATA", "ProgramFiles(x86)") if key in os.environ
         for p in [Path(os.environ[key]) / ("Programs" if key == "LOCALAPPDATA" else "") /
                   "Inno Setup 6/ISCC.exe"] if p.is_file()), None)
    if not compiler:
        sys.exit("Install Inno Setup 6 or specify ISCC.exe via ISCC")
    sign = ["/DSignedBuild", f"/Swavora=$q{signer}$q $f"] if signer else []
    subprocess.run([compiler, "/Qp", f"/O{output}", f"/DAppVersion={VERSION}",
                    f"/DPackageArch={ARCH}", "/DAllowedArch=" + ("arm64" if ARCH == "arm64" else "x64compatible"),
                    f"/DPayload={root}", f"/DChineseMessages={chinese}",
                    f"/DAssociations={registry}", *sign, WINDOWS / "installer/setup.iss"],
                   check=True, timeout=600)


def verify(folder, tmp):
    files = [ZIP, SETUP]
    expected = "".join(f"{digest(folder / name)}  {name}\n" for name in files)
    if (folder / "SHA256SUMS").read_text() != expected:
        sys.exit("Artifact checksum mismatch")
    with zipfile.ZipFile(folder / ZIP) as archive:
        if not all(Path(n).parts[:1] == ("Wavora",) and ".." not in Path(n).parts
                   for n in archive.namelist()):
            sys.exit("Unexpected path in ZIP")
        archive.extractall(tmp)
    check_architecture(tmp / "Wavora", ARCH)
    probe(tmp / "Wavora/bin/wavora.exe", tmp)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--verify", action="store_true")
    args = parser.parse_args()
    prefixes = {"x64": "ucrt64", "arm64": "clangarm64"}
    if sys.platform != "win32" or PREFIX.name.lower() != prefixes.get(ARCH):
        sys.exit("Run build.sh package or verify under MSYS2 UCRT64 or CLANGARM64")
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    target.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=target) as d:
        tmp = Path(d)
        if args.verify:
            verify(OUT, tmp)
            return
        root = tmp / "payload/Wavora"
        exe = stage(root)
        check_architecture(root, ARCH)
        signer = os.getenv("WAVORA_SIGN_TOOL")
        if signer:
            subprocess.run([signer, exe], check=True, timeout=120)
        probe(exe, tmp)
        output = tmp / "artifacts"
        output.mkdir()
        with zipfile.ZipFile(output / ZIP, "w", zipfile.ZIP_DEFLATED) as archive:
            for f in sorted(root.rglob("*")):
                if f.is_file():
                    archive.write(f, f.relative_to(root.parent))
        installer(root, output, tmp, signer)
        sums = "".join(f"{digest(output / name)}  {name}\n" for name in (ZIP, SETUP))
        (output / "SHA256SUMS").write_text(sums, encoding="ascii", newline="\n")
        verify(output, tmp)
        OUT.mkdir(parents=True, exist_ok=True)
        for name in (ZIP, SETUP, "SHA256SUMS"):
            put(output / name, OUT / name)
        print(sums)


if __name__ == "__main__":
    main()
