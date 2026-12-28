// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Net.Http;
using System.Text;
using System.Text.RegularExpressions;
using System.Collections.Generic;
using System.Linq;
using System.Diagnostics;
using System.Security.Cryptography;
using System.Web.Script.Serialization;

internal sealed class Asset {
    public string name {get;set;}
    public string digest {get;set;}
    public long size {get;set;}
    public string browser_download_url {get;set;}
}
internal sealed class Release {
    public string url {get;set;}
    public string html_url {get;set;}
    public string name {get;set;}
    public string tag_name {get;set;}
    public bool draft {get;set;}
    public bool prerelease {get;set;}
    public bool immutable {get;set;}
    public Asset[] assets {get;set;}
}
internal sealed class Package {
    public string tag {get;set;}
    public string version {get;set;}
    public string commit {get;set;}
    public int protocol {get;set;}
    public Dictionary<string,string> files {get;set;}
}
internal static class Feed {
    public const string Page="https://github.com/Nevaseme/Vez";
    const string Api="https://api.github.com/repositories/1514932096/releases";
    const string LegacyApi="https://api.github.com/repositories/1510311169/releases";
    public const string Archive="Zed-Typst-Windows-x64.zip";
    const string UpdatePrefix="Zed-Typst-Update-x64-";
    // These are the only files that an update can borrow from an installed slot.
    static readonly string[] Reusable={"app/Zed.exe","app/bin/zed.exe","app/conpty.dll",
        "app/x64/OpenConsole.exe","runtime/tinymist.exe","app/pdfium.dll"};
    public const string Program="Zed-Typst-Manager.exe";
    internal const string LegacyExample="example.typ";
    public const string Editor=@"app\Zed.exe";
    public static readonly Regex Tag=new Regex(@"\Av([0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,5})-r([1-9][0-9]{0,16})\z");
    public static readonly string[] Critical={"app/Zed.exe","app/bin/zed.exe","app/conpty.dll","app/x64/OpenConsole.exe",
        "runtime/tinymist.exe","runtime/typst/extension.wasm","runtime/typst/extension.toml","runtime/typst/grammars/typst.wasm",
        "licenses/LICENSE-GPL","typst-index.inc",Program};
    const int MaxDownload=512*1024*1024;
    const int MaxExtract=1024*1024*1024;
    public static T Read<T>(string path) {
        using(var f=new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite|FileShare.Delete))
        using(var r=new StreamReader(f,Encoding.UTF8))return Json<T>(r.ReadToEnd());
    }
    public static T Json<T>(string text){return new JavaScriptSerializer().Deserialize<T>(text);}
    public static string Hash(string path) {
        using(var f=File.OpenRead(path))return Hash(f);
    }
    static string Hash(Stream f) {
        using(var sha=SHA256.Create())return BitConverter.ToString(sha.ComputeHash(f)).Replace("-","").ToLowerInvariant();
    }
    static void Expect(bool ok,string message){if(!ok)throw new InvalidDataException(message);}
    static HttpClient NewClient(){
        var c=new HttpClient(new HttpClientHandler{AllowAutoRedirect=false,UseCookies=false});
        c.DefaultRequestHeaders.UserAgent.ParseAdd("Vez/"+Manager.AppVersion);
        c.Timeout=TimeSpan.FromSeconds(40);
        return c;
    }
    internal sealed class MissingRelease : IOException {
        internal MissingRelease() : base(I18n.T("この版は配布を終了しました。","This release is no longer available.")) {}
    }
    static HttpResponseMessage Request(HttpClient c,string url) {
        Uri uri=new Uri(url);
        for(int i=0;i<5;i++){
            string h=uri.Host;
            Expect(uri.Scheme=="https"&&uri.IsDefaultPort&&uri.UserInfo==""&&
                (h=="api.github.com"||h=="github.com"||h=="release-assets.githubusercontent.com"||h=="objects.githubusercontent.com"||h=="github-releases.githubusercontent.com"),
                I18n.T("配布元を確認できません。","Cannot verify the download source."));
            var res=c.GetAsync(uri,HttpCompletionOption.ResponseHeadersRead).GetAwaiter().GetResult();
            if(res.StatusCode==HttpStatusCode.OK)return res;
            int code=(int)res.StatusCode;
            var next=res.Headers.Location;
            res.Dispose();
            if(code==404 && (url==Api+"/latest"||url.StartsWith(Api+"/tags/",StringComparison.Ordinal)||
                url.StartsWith(LegacyApi+"/tags/",StringComparison.Ordinal)))throw new MissingRelease();
            if(code>=300 && code<400 && next!=null){uri=new Uri(uri,next);continue;}
            throw new IOException(I18n.T("GitHub に接続できませんでした (HTTP ","GitHub returned HTTP ")+code+I18n.T(")。しばらくしてから再試行してください。",". Try again later."));
        }
        throw new IOException(I18n.T("GitHub のリダイレクトが多すぎます。","Too many redirects from GitHub."));
    }
    static int ReadBlock(Stream stream,byte[] data) {
        var op=stream.ReadAsync(data,0,data.Length);
        if(!op.Wait(90000))throw new IOException(I18n.T("ダウンロードがタイムアウトしました。","Download timed out."));
        return op.GetAwaiter().GetResult();
    }
    static string Fetch(string suffix,bool legacy=false) {
#if TEST
        if(Environment.GetEnvironmentVariable("ZTM_TEST_OFFLINE")=="1")throw new HttpRequestException("Offline");
        var previous=Environment.GetEnvironmentVariable("ZTM_TEST_LEGACY_JSON");
        if(legacy&&suffix.StartsWith("?"))return "[]";
        if(!String.IsNullOrEmpty(previous)){
            if(legacy)return File.ReadAllText(previous,Encoding.UTF8);
            if(Environment.GetEnvironmentVariable("ZTM_TEST_EMPTY_FEED")=="1")throw new MissingRelease();
        }
        var path=Environment.GetEnvironmentVariable(suffix.StartsWith("?")?"ZTM_TEST_LIST":"ZTM_TEST_JSON");
        if(!String.IsNullOrEmpty(path))return File.ReadAllText(path,Encoding.UTF8);
#endif
        using(var client=NewClient())
        using(var res=Request(client,(legacy?LegacyApi:Api)+suffix))
        using(var stream=res.Content.ReadAsStreamAsync().GetAwaiter().GetResult())
        using(var result=new MemoryStream()){
            var b=new byte[32768];int n;
            while((n=ReadBlock(stream,b))>0){
                Expect(result.Length+n<=2097152,I18n.T("リリース情報が大きすぎます。","Release metadata is too large."));
                result.Write(b,0,n);
            }
            return Encoding.UTF8.GetString(result.GetBuffer(),0,(int)result.Length);
        }
    }
    // During migration the new feed can be empty. Only an actual 404 can
    // consult the original repository. Never retry a broken or untrusted release.
    static Release Lookup(string suffix){
        string data;
        try{data=Fetch(suffix);}
        catch(MissingRelease){data=Fetch(suffix,true);}
        return Json<Release>(data);
    }
    public static Release Latest(){return Lookup("/latest");}
    public static Release ByTag(string tag){
        Expect(Tag.IsMatch(tag??""),I18n.T("版名が不正です。","Invalid release tag."));
#if TEST
        if(tag==Environment.GetEnvironmentVariable("ZTM_TEST_MISSING_TAG"))throw new MissingRelease();
#endif
        var release=Lookup("/tags/"+tag);
        Expect(release!=null&&release.tag_name==tag,I18n.T("指定した版を確認できません。","The selected release could not be verified."));
        Validate(release);
        return release;
    }
    public static Release[] History(int page,out bool more){
        if(page<1)throw new ArgumentOutOfRangeException("page");
        var list=Json<Release[]>(Fetch("?per_page=25&page="+page));
        more=list.Length==25;
        if(more)return list;
        var old=Json<Release[]>(Fetch("?per_page=25&page=1",true));
        return list.Concat(old).ToArray();
    }
    public static string Label(Release release){
        var m=Regex.Match(release.name??"",@"\b(Vez|Manager|Zed Typst)\s+(\d+\.\d+\.\d+)");
        var v=Tag.Match(release.tag_name);
        return (m.Success?(m.Groups[1].Value=="Vez"?"Vez ":"Zed Typst ")+m.Groups[2].Value+"  ·  ":"")+"Zed "+v.Groups[1].Value+"  ·  r"+v.Groups[2].Value;
    }
    // Fetch uses the repository ID. Derive the current name from that response,
    // then require both the release page and every asset to match it exactly.
    static readonly Regex ReleaseApi=new Regex(@"\Ahttps://api\.github\.com/repos/Nevaseme/([A-Za-z0-9_-][A-Za-z0-9_.-]{0,99})/releases/[1-9][0-9]*\z");
    static string ReleasePage(Release release){
        var match=ReleaseApi.Match(release.url??"");
        string page="https://github.com/Nevaseme/"+match.Groups[1].Value;
        Expect(match.Success&&release.html_url==page+"/releases/tag/"+release.tag_name,
            I18n.T("リリースの配布元を確認できません。","Cannot verify the release origin."));
        return page;
    }
    static Asset ValidatedAsset(Release release,string name){
        var file=release.assets.SingleOrDefault(a=>a.name==name);
        Expect(file!=null&&file.size>0&&file.size<=MaxDownload&&
            file.browser_download_url==ReleasePage(release)+"/releases/download/"+release.tag_name+"/"+name&&
            Regex.IsMatch(file.digest??"",@"\Asha256:[0-9a-f]{64}\z"),I18n.T("リリースの検証に失敗しました。","Could not verify release file  ")+name);
        return file;
    }
    public static Asset Validate(Release release) {
        Expect(release!=null && release.immutable && !release.draft && !release.prerelease &&
            Tag.IsMatch(release.tag_name??"") && release.assets!=null,I18n.T("保護済みの正式リリースを確認できません。","Could not verify an immutable stable release."));
        foreach(string name in new[]{Program,"editor-sources.zip","dependency-sources.zip","BUILD.json"})
            ValidatedAsset(release,name);
        return ValidatedAsset(release,Archive);
    }
    public static void Download(Asset asset,string target) {
#if TEST
        var source=Environment.GetEnvironmentVariable(asset.name==Archive?"ZTM_TEST_ZIP":asset.name==Program?"ZTM_TEST_MANAGER":"ZTM_TEST_UPDATE");
        if(!String.IsNullOrEmpty(source))File.Copy(source,target);
        else
#endif
        using(var client=NewClient())
        using(var res=Request(client,asset.browser_download_url))
        using(var input=res.Content.ReadAsStreamAsync().GetAwaiter().GetResult())
        using(var file=new FileStream(target,FileMode.CreateNew,FileAccess.Write,FileShare.None)){
            var buffer=new byte[131072];int n;
            var watch=Stopwatch.StartNew();
            while((n=ReadBlock(input,buffer))>0){
                Expect(file.Length+n<=asset.size,I18n.T("ファイルサイズが配布情報と一致しません。","File size differs from published metadata."));
                file.Write(buffer,0,n);
                if(watch.ElapsedMilliseconds>350){
                    Manager.Progress(String.Format(I18n.T("ダウンロード中   {0:N1} / {1:N1} MB","Downloading   {0:N1} / {1:N1} MB"),file.Length/1e6,asset.size/1e6),(int)(file.Length*85/asset.size));
                    watch.Restart();
                }
            }
        }
        Manager.Progress(I18n.T("ダウンロードを検証中…","Verifying download…"),86);
        Expect(new FileInfo(target).Length==asset.size&&"sha256:"+Hash(target)==asset.digest,I18n.T("SHA-256 が一致しません。インストールを中止しました。","SHA-256 mismatch. Installation stopped."));
    }
    internal static string SafeFile(string dir,string name) {
        Expect(name.Length>0 && name.Length<=168 && name.Split('/').All(s=>Regex.IsMatch(s,@"\A[a-zA-Z0-9_-][a-zA-Z0-9._-]*\z") &&
            !s.EndsWith(".")&&!Regex.IsMatch(s,@"(?i)\A(con|aux|prn|nul|com\d|lpt\d)(\.|\z)")),
            I18n.T("パッケージのファイル名が不正です。","Invalid package file name."));
        return Path.Combine(dir,name.Replace('/','\\'));
    }
    public static Asset TryUpdate(Release release,Slot slot,string target) {
        if(slot==null)return null;
        var dir=slot.PathName();
        var index=Path.Combine(dir,"package.json");
        if(!File.Exists(index)||Hash(index)!=slot.index)return null;
        var current=Read<Package>(index);
        string name=UpdatePrefix+current.files["app/Zed.exe"]+".zip";
        if(!release.assets.Any(a=>a.name==name))return null;
        var asset=ValidatedAsset(release,name);
        Manager.Progress(I18n.T("差分をダウンロード中…","Downloading changes…"),4);
        Download(asset,target);
        using(var zip=ZipFile.OpenRead(target)){
            var entry=zip.GetEntry("package.json");
            Expect(entry!=null&&entry.Length<262144,I18n.T("更新情報が不正です。","Invalid update metadata."));
            Package next;
            using(var reader=new StreamReader(entry.Open(),Encoding.UTF8))
                next=Json<Package>(reader.ReadToEnd());
            Expect(next.tag==release.tag_name&&next.protocol==1,I18n.T("更新版が一致しません。","Update version mismatch."));
            foreach(var key in Reusable){
                string hash;
                string file=SafeFile(dir,key);
                if(!next.files.TryGetValue(key,out hash)||!File.Exists(file)||Hash(file)!=hash)return null;
            }
        }
        return asset;
    }
    public static Package Extract(string archive,string dir,Release release,string previous) {
        Manager.Progress(I18n.T("展開中…","Extracting files…"),89);
        var seen=new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        string exampleHash=null;
        Directory.CreateDirectory(dir);
        using(var zip=ZipFile.OpenRead(archive)){
            Expect(zip.Entries.Count+(previous==null?0:Reusable.Length)<=128,I18n.T("パッケージの項目が多すぎます。","Too many entries in the package."));
            long remaining=MaxExtract;
            if(previous!=null){
                foreach(var key in Reusable){
                    string src=SafeFile(previous,key),dest=SafeFile(dir,key);
                    remaining-=new FileInfo(src).Length;
                    Expect(remaining>=0&&seen.Add(key),I18n.T("更新サイズが不正です。","Invalid update size."));
                    Directory.CreateDirectory(Path.GetDirectoryName(dest));
                    File.Copy(src,dest,false);
                }
            }
            var buffer=new byte[131072];
            foreach(var e in zip.Entries){
                var path=SafeFile(dir,e.FullName);
                Expect(seen.Add(e.FullName)&&e.Length<=remaining&&e.Length>=0&&
                    ((e.FullName!="package.json"&&e.FullName!=LegacyExample)||e.Length<262144),I18n.T("不正な圧縮ファイルです。","Invalid archive."));
                // Managers through 2.7.0 require this entry to update. Validate
                // it like the rest of the ZIP, without installing a document.
                bool legacy=e.FullName==LegacyExample;
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                using(var from=e.Open())
                using(Stream to=legacy?(Stream)new MemoryStream((int)e.Length):new FileStream(path,FileMode.CreateNew,FileAccess.Write,FileShare.None)){
                    int n;
                    while((n=from.Read(buffer,0,buffer.Length))>0){
                        Expect(to.Length+n<=e.Length,I18n.T("展開サイズが一致しません。","Extracted file size mismatch."));
                        to.Write(buffer,0,n);
                    }
                    Expect(to.Length==e.Length,I18n.T("一部のファイルが不足しています。","Some files are missing."));
                    if(legacy){to.Position=0;exampleHash=Hash(to);}
                }
                remaining-=e.Length;
            }
        }
        Manager.Progress(I18n.T("ファイルを検証中…","Verifying files…"),94);
        var p=Verify(dir,release.tag_name,null,exampleHash);
        Expect(p.files.Count+1==seen.Count&&p.files.Keys.All(seen.Contains)&&!p.files.ContainsKey("package.json")&&
            "sha256:"+p.files[Program]==release.assets.Single(x=>x.name==Program).digest,I18n.T("更新用ファイルが一致しません。","Update files do not match."));
        return p;
    }
    public static Package Verify(string dir,string tag,string installedManager=null,string exampleHash=null) {
        var p=Read<Package>(Path.Combine(dir,"package.json"));
        Expect(p.protocol==1&&p.tag==tag&&Tag.Match(tag).Groups[1].Value==p.version&&
            Regex.IsMatch(p.commit??"",@"\A[0-9a-f]{40}\z")&&p.files!=null&&Critical.All(p.files.ContainsKey),
            I18n.T("必要なファイルが見つかりません。","A required file is missing."));
        foreach(var entry in p.files){
            var file=SafeFile(dir,entry.Key);
            if(entry.Key==LegacyExample){
                if(exampleHash!=null){
                    Expect(exampleHash==entry.Value,I18n.T("ファイルが破損しています。","Damaged file  ")+entry.Key);
                    continue;
                }
                if(installedManager!=null&&!File.Exists(file))continue;
            }
            // Fresh archives always include the controller. Only a verified installed
            // manifest may account for it separately from the editor files.
            if(entry.Key==Program&&installedManager!=null&&entry.Value==installedManager&&!File.Exists(file))continue;
            Expect(Hash(file)==entry.Value,I18n.T("ファイルが破損しています。","Damaged file  ")+entry.Key);
        }
        return p;
    }
}
