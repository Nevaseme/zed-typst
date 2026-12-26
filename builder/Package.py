"""Assemble the Windows package and the separate, corresponding source downloads."""
from pathlib import Path
import argparse, hashlib, json, os, re, shutil, tarfile, zipfile
import core as editor

root=Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser()
parser.add_argument("--tag",required=True)
parser.add_argument("--builder",required=True)
parser.add_argument("--manager-version",required=True)
args=parser.parse_args()
def require(value,msg):
    if not value: raise ValueError(msg)
def sha(p):
    with p.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()

core=root/"out/core"
dest=root/"out/release"
dest.mkdir(parents=True,exist_ok=False)
tools=root/".build/runtime"
build=json.loads((core/"BUILD.json").read_text(encoding="utf-8-sig"))
editor.verify(core, build)
# Reject placeholder files before the installer test asks Windows to launch them.
for name in ("app/Zed.exe", "app/bin/zed.exe", "app/x64/OpenConsole.exe", "app/conpty.dll"):
    with (core / name).open("rb") as exe:
        require(exe.read(2) == b"MZ", "Missing executable header: " + name)
        exe.seek(0x3c)
        exe.seek(int.from_bytes(exe.read(4), "little"))
        require(exe.read(6) == b"PE\x00\x00\x64\x86", "Expected Windows x64: " + name)
ver=build["version"]
require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+",ver),"Version format")
require(re.fullmatch("v"+re.escape(ver)+r"-r[1-9][0-9]{0,16}",args.tag),"Tag and version mismatch")
require(re.fullmatch("[0-9a-f]{40}",build["commit"]) and re.fullmatch("[0-9a-f]{40}",args.builder),"Commit format")
require(sha(tools/"typst.tar.gz")=="39c313ea23b3bf32e9c2222837dbd65845a14423e6dfcc79d37bb460787a3031","Extension checksum")
require(sha(tools/"tinymist.zip")=="be57e4a5776ebebc231e9562f67454bf65f77633f5c29951e9c4dba9a83a99d1","Tinymist archive checksum")
require(sha(tools/"tinymist.exe")=="8fd27b8f5eecf4de796d7c79bf49f53178c2e3a50d9d8d7d30641fe0a3b08b4d","Tinymist checksum")
files={}
def add(name,p):
    require(name not in files and p.is_file() and not p.is_symlink(),"Missing or duplicate "+name)
    require(all(re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9._-]*",x) for x in name.split("/")),name)
    files[name]=p
for f in ("app/Zed.exe","app/bin/zed.exe","app/x64/OpenConsole.exe","app/conpty.dll",
           "licenses/DEPENDENCIES-NOTICE.txt","licenses/LICENSE-GPL","licenses/LICENSE-APACHE",
           "licenses/dependency-notices.zip","licenses/RUST-PACKAGES.tsv"):
    if f.endswith('DEPENDENCIES-NOTICE.txt'):add(f,root/f)
    else:add(f,core/f)
if (core/"app/WebView2Loader.dll").exists():add("app/WebView2Loader.dll",core/"app/WebView2Loader.dll")
for name in editor.PREVIEW:
    add("app/preview-v2/"+name,root/"preview"/name)
for f in ("conpty-LICENSE.txt","conpty-NOTICE.md.txt","tinymist-LICENSE.txt","tree-sitter-typst-LICENSE.txt","typst-zed-LICENSE.txt","ratex-LICENSE.txt"):
    add("licenses/"+f,root/"licenses"/f)
require(sha(tools/"pdfjs.tgz")=="7461aefcd27c4ef0dd76f9ca5760f09466eb6b3f934432670c12132e7b3d6faa","PDF.js checksum")
with tarfile.open(tools/"pdfjs.tgz") as archive:
    for name in ("pdf.min.mjs","pdf.worker.min.mjs","LICENSE"):
        member=archive.getmember("package/"+("" if name=="LICENSE" else "build/")+name)
        require(member.isfile(),"PDF.js file")
        p=tools/("pdfjs-"+name)
        p.write_bytes(archive.extractfile(member).read())
        add("licenses/pdfjs-LICENSE.txt" if name=="LICENSE" else "app/pdfjs/"+name,p)
manager="Zed-Typst-Manager.exe"
setup="Zed-Typst-Setup.exe"
shutil.copyfile(root/"out"/setup,dest/setup)
shutil.copyfile(root/"out"/manager,dest/manager)
require(sha(dest/manager)!=sha(dest/setup),"Setup and Manager must be distinct")
add(manager,dest/manager)
for f in ("example.typ","typst-index.inc"):add(f,root/"manager"/f)
add("runtime/tinymist.exe",tools/"tinymist.exe")
with tarfile.open(tools/"typst.tar.gz") as archive:
    for m in archive:
        if m.isdir():continue
        name=m.name.removeprefix("./")
        require(m.isfile() and all(re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9._-]*",part) for part in name.split("/")),"Extension path")
        p=tools/"typst"/name
        p.parent.mkdir(parents=True,exist_ok=True)
        p.write_bytes(archive.extractfile(m).read())
        add("runtime/typst/"+name,p)
for fn in ("editor-sources.zip","dependency-sources.zip"):
    with zipfile.ZipFile(core/fn) as z:
        require(z.testzip() is None,"Damaged "+fn)
        if fn.startswith("editor"):
            require(hashlib.sha256(z.read("editor/Cargo.lock")).hexdigest()==build["cargoLockSha256"],"Lock mismatch")
            modules=["editor/crates/zed/src/"+f for f in ("typst_preview.rs","typst_tools.rs","pdf_edit.rs","pdf_source.rs","live_pages.rs","live_preview.rs")]
            modules+=["editor/crates/settings_ui/src/typst_features.rs"]
            modules+=["editor/crates/markdown/src/"+f for f in ("markdown_math.rs","math_delimiters.rs","math_raster.rs")]
            for name in modules:
                require(name in z.namelist(),"Missing preview source")
                require(z.read(name).replace(b"\r\n",b"\n")== (root/"src"/Path(name).name).read_bytes().replace(b"\r\n",b"\n"),"Rebuild the editor after changing preview sources")
    shutil.copyfile(core/fn,dest/fn)
require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+",args.manager_version),"Manager version format")
add("app/TypstTools.exe",root/"out/TypstTools.exe")
build.update(tag=args.tag,builderCommit=build.get("builderCommit",args.builder),managerVersion=args.manager_version,
             packageKey=editor.package_key(build["coreKey"]),
             runtime={"tinymist":"0.15.14","typst":"0.2.2","pdfjs":"6.5.438"})
(dest/"BUILD.json").write_text(json.dumps(build,indent=2)+"\n",encoding="utf-8")
manifest={"version":ver,"tag":args.tag,"commit":build["commit"],"protocol":1,
          "files":{name:sha(p) for name,p in sorted(files.items())}}
reusable={"app/Zed.exe","app/bin/zed.exe","app/conpty.dll","app/x64/OpenConsole.exe",
          "runtime/tinymist.exe","app/pdfjs/pdf.min.mjs","app/pdfjs/pdf.worker.min.mjs"}
require(reusable <= files.keys(), "Missing reusable files")
patch="Zed-Typst-Update-x64-"+manifest["files"]["app/Zed.exe"]+".zip"
for archive,skip in ((editor.PACKAGE, set()),(patch, reusable)):
    with zipfile.ZipFile(dest/archive,"w",compression=zipfile.ZIP_DEFLATED,compresslevel=6) as z:
        for name,p in sorted(files.items()):
            if name not in skip:
                z.write(p,name,compress_type=zipfile.ZIP_STORED if name.endswith(".zip") else zipfile.ZIP_DEFLATED)
        z.writestr("package.json",json.dumps(manifest,indent=2))
    print(archive, (dest/archive).stat().st_size, "bytes")
digest="".join(sha(p)+"  "+p.name+"\n" for p in sorted(dest.glob("*")) if p.is_file() and p.name!="SHA256SUMS.txt")
(dest/"SHA256SUMS.txt").write_text(digest,encoding="ascii")
print(digest)
