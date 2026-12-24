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
    public const string Page="https://github.com/Nevaseme/zed-typst";
    const string Api="https://api.github.com/repositories/1510311169/releases/latest";
    public const string Archive="Zed-Typst-Windows-x64.zip";
    public const string Program="Zed-Typst-Manager.exe";
    public const string Editor=@"app\Zed.exe";
    public static readonly Regex Tag=new Regex(@"\Av([0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,5})-r([1-9][0-9]{0,16})\z");
    public static readonly string[] Critical={"app/Zed.exe","app/bin/zed.exe","app/conpty.dll","app/x64/OpenConsole.exe",
        "runtime/tinymist.exe","runtime/typst/extension.wasm","runtime/typst/extension.toml","runtime/typst/grammars/typst.wasm",
        "licenses/LICENSE-GPL","typst-index.inc","example.typ",Program};
    const int MaxDownload=512*1024*1024;
    const int MaxExtract=1024*1024*1024;
    public static T Read<T>(string path) {
        using(var f=new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite|FileShare.Delete))
        using(var r=new StreamReader(f,Encoding.UTF8))return Json<T>(r.ReadToEnd());
    }
    public static T Json<T>(string text){return new JavaScriptSerializer().Deserialize<T>(text);}
    public static string Hash(string path) {
        using(var f=File.OpenRead(path))
        using(var sha=SHA256.Create())return BitConverter.ToString(sha.ComputeHash(f)).Replace("-","").ToLowerInvariant();
    }
    static void Expect(bool ok,string message){if(!ok)throw new InvalidDataException(message);}
    static HttpClient NewClient(){
        var c=new HttpClient(new HttpClientHandler{AllowAutoRedirect=false,UseCookies=false});
        c.DefaultRequestHeaders.UserAgent.ParseAdd("Zed-Typst-Manager/2.0");
        c.Timeout=TimeSpan.FromSeconds(40);
        return c;
    }
    static HttpResponseMessage Request(HttpClient c,string url) {
        Uri uri=new Uri(url);
        for(int i=0;i<5;i++){
            string h=uri.Host;
            Expect(uri.Scheme=="https"&&uri.IsDefaultPort&&uri.UserInfo==""&&
                (h=="api.github.com"||h=="github.com"||h=="release-assets.githubusercontent.com"||h=="objects.githubusercontent.com"||h=="github-releases.githubusercontent.com"),
                "配布元を確認できません。");
            var res=c.GetAsync(uri,HttpCompletionOption.ResponseHeadersRead).GetAwaiter().GetResult();
            if(res.StatusCode==HttpStatusCode.OK)return res;
            int code=(int)res.StatusCode;
            var next=res.Headers.Location;
            res.Dispose();
            if(code>=300 && code<400 && next!=null){uri=new Uri(uri,next);continue;}
            throw new IOException("GitHub に接続できませんでした (HTTP "+code+")。しばらくしてから再試行してください。");
        }
        throw new IOException("GitHub のリダイレクトが多すぎます。");
    }
    static int ReadBlock(Stream stream,byte[] data) {
        var op=stream.ReadAsync(data,0,data.Length);
        if(!op.Wait(90000))throw new IOException("ダウンロードがタイムアウトしました。");
        return op.GetAwaiter().GetResult();
    }
    public static Release Latest() {
#if TEST
        var path=Environment.GetEnvironmentVariable("ZTM_TEST_JSON");
        if(!String.IsNullOrEmpty(path))return Read<Release>(path);
#endif
        using(var client=NewClient())
        using(var res=Request(client,Api))
        using(var stream=res.Content.ReadAsStreamAsync().GetAwaiter().GetResult())
        using(var result=new MemoryStream()){
            var b=new byte[32768];int n;
            while((n=ReadBlock(stream,b))>0){
                Expect(result.Length+n<=2097152,"リリース情報が大きすぎます。");
                result.Write(b,0,n);
            }
            return Json<Release>(Encoding.UTF8.GetString(result.ToArray()));
        }
    }
    public static Asset Validate(Release release) {
        Expect(release!=null && release.immutable && !release.draft && !release.prerelease &&
            Tag.IsMatch(release.tag_name??"") && release.assets!=null,"保護済みの正式リリースを確認できません。");
        foreach(string name in new[]{Archive,Program,"editor-sources.zip","dependency-sources.zip","BUILD.json"}){
            var file=release.assets.SingleOrDefault(a=>a.name==name);
            Expect(file!=null&&file.size>0&&file.size<=MaxDownload&&
                file.browser_download_url==Page+"/releases/download/"+release.tag_name+"/"+name&&
                Regex.IsMatch(file.digest??"",@"\Asha256:[0-9a-f]{64}\z"),"リリースの検証に失敗しました。"+name);
        }
        return release.assets.Single(a=>a.name==Archive);
    }
    public static void Download(Asset asset,string target) {
#if TEST
        var source=Environment.GetEnvironmentVariable("ZTM_TEST_ZIP");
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
                Expect(file.Length+n<=asset.size,"ファイルサイズが配布情報と一致しません。");
                file.Write(buffer,0,n);
                if(watch.ElapsedMilliseconds>350){
                    Manager.Progress(String.Format("ダウンロード中   {0:N1} / {1:N1} MB",file.Length/1e6,asset.size/1e6),(int)(file.Length*85/asset.size));
                    watch.Restart();
                }
            }
        }
        Manager.Progress("ダウンロードを検証中…",86);
        Expect(new FileInfo(target).Length==asset.size&&"sha256:"+Hash(target)==asset.digest,"SHA-256 が一致しません。インストールを中止しました。");
    }
    static string SafeFile(string dir,string name) {
        Expect(name.Length>0 && name.Length<=168 && name.Split('/').All(s=>Regex.IsMatch(s,@"\A[a-zA-Z0-9_-][a-zA-Z0-9._-]*\z") &&
            !s.EndsWith(".")&&!Regex.IsMatch(s,@"(?i)\A(con|aux|prn|nul|com\d|lpt\d)(\.|\z)")),
            "パッケージのファイル名が不正です。");
        return Path.Combine(dir,name.Replace('/','\\'));
    }
    public static Package Extract(string archive,string dir,Release release) {
        Manager.Progress("展開中…",89);
        var seen=new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        Directory.CreateDirectory(dir);
        using(var zip=ZipFile.OpenRead(archive)){
            Expect(zip.Entries.Count<=128,"パッケージの項目が多すぎます。");
            long remaining=MaxExtract;
            var buffer=new byte[131072];
            foreach(var e in zip.Entries){
                var path=SafeFile(dir,e.FullName);
                Expect(seen.Add(e.FullName)&&e.Length<=remaining&&e.Length>=0&&
                    (e.FullName!="package.json"||e.Length<262144),"不正な圧縮ファイルです。");
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                using(var from=e.Open())
                using(var to=new FileStream(path,FileMode.CreateNew,FileAccess.Write,FileShare.None)){
                    int n;
                    while((n=from.Read(buffer,0,buffer.Length))>0){
                        Expect(to.Length+n<=e.Length,"展開サイズが一致しません。");
                        to.Write(buffer,0,n);
                    }
                    Expect(to.Length==e.Length,"一部のファイルが不足しています。");
                }
                remaining-=e.Length;
            }
        }
        Manager.Progress("ファイルを検証中…",94);
        var p=Verify(dir,release.tag_name);
        Expect(p.files.Count+1==seen.Count&&p.files.Keys.All(seen.Contains)&&!p.files.ContainsKey("package.json")&&
            "sha256:"+p.files[Program]==release.assets.Single(x=>x.name==Program).digest,"更新用ファイルが一致しません。");
        return p;
    }
    public static Package Verify(string dir,string tag) {
        var p=Read<Package>(Path.Combine(dir,"package.json"));
        Expect(p.protocol==1&&p.tag==tag&&Tag.Match(tag).Groups[1].Value==p.version&&
            Regex.IsMatch(p.commit??"",@"\A[0-9a-f]{40}\z")&&p.files!=null&&Critical.All(p.files.ContainsKey),
            "必要なファイルが見つかりません。");
        foreach(var entry in p.files)Expect(Hash(SafeFile(dir,entry.Key))==entry.Value,"ファイルが破損しています。"+entry.Key);
        return p;
    }
}
