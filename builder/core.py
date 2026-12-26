# SPDX-License-Identifier: GPL-3.0-or-later
"""Choose an editor build or reuse a verified core from an immutable release."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
REPO = "Nevaseme/zed-typst"
TARGET = "x86_64-pc-windows-msvc"
TAG = r"v(\d+\.\d+\.\d+)-r[1-9][0-9]{0,16}"
PACKAGE = "Zed-Typst-Windows-x64.zip"
SOURCES = ("editor-sources.zip", "dependency-sources.zip")
CORE = ("app/Zed.exe", "app/bin/zed.exe", "app/conpty.dll", "app/x64/OpenConsole.exe",
        "licenses/LICENSE-APACHE", "licenses/LICENSE-GPL", "licenses/dependency-notices.zip",
        "licenses/RUST-PACKAGES.tsv", *SOURCES)
LOADER = "app/WebView2Loader.dll"
PREVIEW = ("pdf_edit.js", "pdf_edit.html", "zoom.js")
# Keep new editor inputs under src/. The preview-v2 directory is a versioned
# interface with the Rust host. Change the host for incompatible IPC changes.
EDITOR_INPUTS = ("src", "Apply.ps1", "builder/Build-Editor.ps1", "builder/DrawIcon.ps1",
                 "builder/sources.py", "builder/core.py", ".github/workflows/build.yml")
PACKAGE_INPUTS = ("manager", "tools", "licenses", "preview", "builder/Build-Manager.ps1",
                  "builder/Build-Tools.ps1", "builder/Package.py", "builder/Package.ps1")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def inputs(root, paths, seed):
    files = {}
    for name in paths:
        path = root / name
        require(path.exists(), "Missing build input " + name)
        for item in (path.rglob("*") if path.is_dir() else [path]):
            if item.is_file():
                require(not item.is_symlink(), "Unexpected symlink " + name)
                files[item.relative_to(root).as_posix()] = sha(item)
    data = json.dumps([seed, files], sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(data).hexdigest()


def editor_key(version, commit, root=ROOT):
    require(re.fullmatch(r"\d+\.\d+\.\d+", version) and re.fullmatch("[a-f0-9]{40}", commit),
            "Bad upstream revision")
    return inputs(root, EDITOR_INPUTS, [TARGET, version, commit])


def package_key(key, root=ROOT):
    return inputs(root, PACKAGE_INPUTS, key)


def seal(directory, root=ROOT):
    path = directory / "BUILD.json"
    info = json.loads(path.read_text(encoding="utf-8-sig"))
    require(info["target"] == TARGET, "Unexpected target")
    info["coreKey"] = editor_key(info["version"], info["commit"], root)
    files = CORE + ((LOADER,) if (directory / LOADER).is_file() else ())
    info["coreFiles"] = {name: sha(directory / name) for name in files}
    path.write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")


def compatible(info, key):
    files = info.get("coreFiles")
    return (info.get("target") == TARGET and info.get("coreKey") == key and
            isinstance(files, dict) and set(files) in (set(CORE), set(CORE) | {LOADER}) and
            all(isinstance(d, str) and re.fullmatch("[0-9a-f]{64}", d) for d in files.values()))


def verify(directory, info, root=ROOT):
    key = editor_key(info["version"], info["commit"], root)
    require(compatible(info, key), "Editor inputs changed. Rebuild the editor.")
    require((directory / LOADER).exists() == (LOADER in info["coreFiles"]), "Loader mismatch")
    for name, digest in info["coreFiles"].items():
        path = directory / name
        require(not path.is_symlink() and sha(path) == digest, "Core checksum mismatch " + name)


def decide(version, commit, info, root=ROOT):
    key = editor_key(version, commit, root)
    if info.get("version") != version or info.get("commit") != commit or not compatible(info, key):
        return "build"
    if info.get("packageKey") == package_key(key, root):
        return "skip"
    return "reuse"


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", f"repos/{REPO}/releases{path}"]))


def fetch(release, name, folder):
    tag = release["tag_name"]
    require(re.fullmatch(TAG, tag) and release["immutable"] and not release["draft"]
            and not release["prerelease"], "Untrusted release")
    assets = [a for a in release["assets"] if a["name"] == name]
    require(len(assets) == 1 and assets[0]["state"] == "uploaded", "Missing asset " + name)
    asset = assets[0]
    subprocess.run(["gh", "release", "download", tag, "--repo", REPO, "--dir", str(folder),
                    "--pattern", name], check=True)
    path = folder / name
    require(path.stat().st_size == asset["size"] and "sha256:" + sha(path) == asset["digest"],
            "GitHub release digest mismatch " + name)
    return path


def metadata(release, folder):
    info = json.loads(fetch(release, "BUILD.json", folder).read_text(encoding="utf-8-sig"))
    require(info["tag"] == release["tag_name"] and info["version"] == re.fullmatch(TAG, info["tag"])[1],
            "Release metadata mismatch")
    require(re.fullmatch("[0-9a-f]{40}", info["builderCommit"]), "Invalid builder")
    return info


def plan(version, commit, force):
    if force:
        return "build", ""
    latest = next((r for r in api("?per_page=100") if not r["draft"] and not r["prerelease"]), None)
    if not latest or not latest["tag_name"].startswith(f"v{version}-r") or not latest.get("immutable"):
        return "build", ""
    with tempfile.TemporaryDirectory() as name:
        info = metadata(latest, Path(name))
    route = decide(version, commit, info)
    return route, info["tag"] if route == "reuse" else ""


def extract(package, directory, info, root=ROOT):
    # Never unpack untrusted paths or copy back an old Manager/runtime.
    key = editor_key(info["version"], info["commit"], root)
    require(compatible(info, key), "Cannot reuse this release with the current editor sources")
    with zipfile.ZipFile(package) as z:
        require(len(z.namelist()) == len(set(z.namelist())), "Duplicate package entry")
        index = json.loads(z.read("package.json"))
        require(index["protocol"] == 1, "Unsupported package format")
        require(all(index[k] == info[k] for k in ("version", "tag", "commit")), "Package identity mismatch")
        for name, digest in info["coreFiles"].items():
            if name in SOURCES:
                continue
            require(index["files"][name] == digest, "Package mismatch " + name)
            path = directory / name
            path.parent.mkdir(exist_ok=True, parents=True)
            with z.open(name) as source, path.open("xb") as target:
                shutil.copyfileobj(source, target)
    verify(directory, info, root)


def restore(tag, directory):
    require(re.fullmatch(TAG, tag), "Invalid release tag")
    release = api("/tags/" + tag)
    require(release["tag_name"] == tag, "Release tag mismatch")
    directory.mkdir(parents=True, exist_ok=False)
    info = metadata(release, directory)
    for name in SOURCES:
        fetch(release, name, directory)
    with tempfile.TemporaryDirectory() as tmp:
        extract(fetch(release, PACKAGE, Path(tmp)), directory, info)
    print("Verified editor and corresponding source archives from", tag)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="action", required=True)
    check = commands.add_parser("plan")
    check.add_argument("version")
    check.add_argument("commit")
    check.add_argument("--force", action="store_true")
    commands.add_parser("seal")
    commands.add_parser("check-package")
    commands.add_parser("restore").add_argument("tag")
    args = parser.parse_args()
    stage = ROOT / "out/core"
    if args.action == "seal":
        seal(stage)
    elif args.action == "restore":
        restore(args.tag, stage)
    elif args.action == "check-package":
        published = ROOT / "out/release"
        info = json.loads((published / "BUILD.json").read_text(encoding="utf-8"))
        require(decide(info["version"], info["commit"], info) == "skip", "Inconsistent build inputs")
        with tempfile.TemporaryDirectory() as name:
            for archive in SOURCES:
                shutil.copyfile(published / archive, Path(name) / archive)
            extract(published / PACKAGE, Path(name), info)
        print("Package passed editor recovery test")
    else:
        route, tag = plan(args.version, args.commit, args.force)
        print("Editor decision:", route, tag)
        if route == "reuse":
            Path("reuse.txt").write_text(tag + "\n", encoding="utf-8")
        if "GITHUB_OUTPUT" in os.environ:
            with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
                output.write(f"route={route}\nrelease={tag}\n")
