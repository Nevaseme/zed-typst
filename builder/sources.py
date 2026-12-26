"""Collect reproducible source snapshots from the actual Windows build, with no profiles."""
import argparse, hashlib, json, os, re, subprocess, tarfile, tomllib, zipfile
from pathlib import Path
from collections import defaultdict

root=Path(__file__).resolve().parents[1]
build=root/'.build'
parser=argparse.ArgumentParser()
parser.add_argument('--version',default='1.33.0')
parser.add_argument('--audit',action='store_true')
parser.add_argument('--editor-only',action='store_true')
args=parser.parse_args()
src=build/'zed'
cargo=Path(os.environ.get('CARGO_HOME',Path.home()/'.cargo'))
out=build/'source-bundle'
out.mkdir(exist_ok=True)
raw=(build/'dependencies.txt').read_text(encoding='utf-8-sig').splitlines()
pkgs=defaultdict(list)
for item in tomllib.loads((src/'Cargo.lock').read_text(encoding='utf-8'))['package']:
    pkgs[(item['name'],item['version'])].append(item)
def git(path,*args):
    return subprocess.check_output(['git','-C',str(path),*args])
def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f,'sha256').hexdigest()

def package_archive(package):
    key=package['name']+'-'+package['version']+'.crate'
    return next(cargo.glob('registry/cache/*/'+key),None)

def gitpath(commit):
    for path in cargo.glob('git/checkouts/*/'+commit[:7]+'*'):
        if git(path,'rev-parse','HEAD').decode().strip()==commit: return path
    return None

deps={}
gitdeps={}
rustdeps={}
missing=[]
for line in raw:
    if not line.strip():continue
    namever,license_id,url=line.removesuffix(' (*)').split('|')
    name,version=namever.split(' ')[:2]
    version=version[1:]
    if (name,version) in deps: continue
    options=pkgs[(name,version)]
    if '(https://' in namever:
        rev=namever.split('#')[-1].split(')')[0]
        options=[p for p in options if p.get('source','').split('#')[-1].startswith(rev)]
    elif ':\u005c' in namever:
        options=[p for p in options if 'source' not in p]
    else:
        options=[p for p in options if p.get('source','').startswith('registry+')]
    if len(options)!=1:
        missing.append((name,version,'ambiguous dependency'))
        continue
    pkg=options[0]
    source=pkg.get('source','')
    if source.startswith('git+'):
        revision=source.split('#')[-1]
        if revision not in gitdeps:
            path=gitpath(revision)
            if path is None: missing.append((name,version,'git '+revision))
            gitdeps[revision]=(path,source)
        location='git/'+revision+'.tar.gz'
    elif source.startswith('registry+'):
        archive=package_archive(pkg)
        if archive is None:
            missing.append((name,version,'registry'))
            continue
        rustdeps[archive]=pkg['checksum']
        location='registry/'+archive.name
    elif name=='msvc_spectre_libs':
        raise ValueError('Need crates.io msvc_spectre_libs')
    else:
        location='editor'
    deps[(name,version)]=[name,version,license_id,url,location,source]
print('Resolved packages:',len(deps), 'Rust archives:',len(rustdeps),'Git repositories:',len(gitdeps),flush=True)
if missing: raise SystemExit('Unresolved: '+str(missing[:16]))
if args.audit: raise SystemExit(0)

def clean(v):
    if any(needle in str(v).lower() for needle in (str(Path.home()).lower(),'appdata\\local\\temp')):
        raise ValueError('private path in source index')
    return v
index='Name\tVersion\tLicense expression\tRepository\tSource archive or directory\tSource ID\n'
for key,row in sorted(deps.items()):
    index+=clean('\t'.join(row)+'\n')
(out/'RUST-PACKAGES.tsv').write_text(index,encoding='utf8')
sha=git(src,'rev-parse','HEAD').decode().strip()
changed=git(src,'diff','--name-only','HEAD').decode().splitlines()
extra=['crates/zed/src/'+name for name in ('typst_preview.rs','typst_tools.rs','pdf_edit.rs','pdf_source.rs','live_pages.rs','live_preview.rs','native_pdf.rs')]
extra+=['crates/settings_ui/src/typst_features.rs']
extra+=['crates/markdown/src/'+name for name in ('markdown_math.rs','math_delimiters.rs','math_raster.rs')]
(out/'BUILD.json').write_text(json.dumps({'commit':sha,'version':args.version,'modified':changed+extra,
    'target':'x86_64-pc-windows-msvc','cargoLockSha256':digest(src/'Cargo.lock')},indent=2),encoding='utf8')
paths=[s.decode() for s in git(src,'ls-files','-z').split(b'\0') if s]+extra
def put(z,path,name,compression=zipfile.ZIP_DEFLATED):
    if not path.is_file():raise ValueError('not a file '+str(path))
    if path.is_symlink(): raise ValueError('symlink in Windows checkout '+str(path))
    z.write(path,clean(name),compress_type=compression)
with zipfile.ZipFile(out/'editor-sources.zip','w',compression=zipfile.ZIP_DEFLATED,compresslevel=4) as z:
    for rel in paths:
        put(z,src/rel,'editor/'+rel)
    print('Saved patched editor source',flush=True)
if args.editor_only:raise SystemExit(0)
with zipfile.ZipFile(out/'dependency-sources.zip','w',compression=zipfile.ZIP_STORED) as z:
    for archive,checksum in sorted(rustdeps.items()):
        if digest(archive)!=checksum:raise ValueError('Package checksum mismatch '+archive.name)
        put(z,archive,'registry/'+archive.name,zipfile.ZIP_STORED)
    print('Verified all registry source checksums',flush=True)
    for revision,(directory,url) in sorted(gitdeps.items()):
        arc=out/(revision+'.tar.gz')
        # Do not fetch unrelated LFS objects.
        subprocess.run(['git','-C',str(directory),'archive','--format=tar.gz','-o',str(arc),revision],
                       check=True,env={**os.environ,'GIT_LFS_SKIP_SMUDGE':'1'})
        put(z,arc,'git/'+arc.name,zipfile.ZIP_STORED)
        z.writestr('git/'+revision+'.txt',clean(url)+'\n')
    print('Saved source for every Git revision',flush=True)

def licensefile(name):
    return re.match(r'^(licen[sc]e|notice|font_notice|copying|copyright|authors|unlicense|ofl)(?:$|[-_.])',Path(name).name,re.I)
with zipfile.ZipFile(out/'dependency-notices.zip','w',compression=zipfile.ZIP_DEFLATED) as z:
    for archive in [*sorted(rustdeps),*(out/(rev+'.tar.gz') for rev in sorted(gitdeps))]:
        with tarfile.open(archive,'r:gz') as f:
            for entry in f:
                if not entry.isfile() or not licensefile(entry.name):continue
                if '..' in Path(entry.name).parts or Path(entry.name).is_absolute():raise ValueError('unexpected archive path')
                z.writestr(archive.stem+'/'+entry.name,f.extractfile(entry).read())
    for rel in paths:
        if licensefile(rel):put(z,src/rel,'editor/'+rel)
print('Source and notice bundle ready',flush=True)
