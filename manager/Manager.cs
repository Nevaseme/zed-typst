// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;

[assembly: AssemblyTitle("Zed Typst Manager")]
[assembly: AssemblyProduct("Zed Typst")]
[assembly: AssemblyVersion("2.2.0.0")]
// csc.exe does not emit this attribute automatically. Let Windows negotiate TLS.
[assembly: System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]

internal sealed class Slot {
    public string tag {get;set;}
    public string directory {get;set;}
    public string manager {get;set;}
    public string index {get;set;}
    public string PathName(){
        if(!Feed.Tag.IsMatch(tag??"") || !Regex.IsMatch(directory??"",@"\A[0-9a-f]{16}\z") ||
           !Regex.IsMatch(manager??"",@"\A[0-9a-f]{64}\z")||!Regex.IsMatch(index??"",@"\A[0-9a-f]{64}\z"))
            throw new InvalidDataException("管理ファイルを確認してください。");
        return Path.Combine(Manager.Root,"versions",directory);
    }
    public string Version(){return Feed.Tag.Match(tag).Groups[1].Value;}
    public long Revision(){return long.Parse(Feed.Tag.Match(tag).Groups[2].Value);}
}
internal sealed class Selection {
    public int schema {get;set;}
    public Slot current {get;set;}
    public Slot previous {get;set;}
    public bool tabs {get;set;}
    public bool auto {get;set;}
}
internal sealed class Note {
    public string text {get;set;}
    public int percent {get;set;}
    public bool error {get;set;}
}
internal static class Manager {
    internal static readonly string AppVersion=typeof(Manager).Assembly.GetName().Version.ToString(3);
    static readonly string local=Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
#if TEST
    internal static readonly string Root=Environment.GetEnvironmentVariable("ZTM_TEST_ROOT");
#else
    internal static readonly string Root=Path.Combine(local,"ZedTypst");
#endif
    internal static readonly string Data=Path.Combine(Root,"data");
    internal static readonly string Example=Path.Combine(Root,"sample","main.typ");
    static readonly string[] Commands="install update repair auto rollback official tabs pause resume".Split(' ');
    static readonly UTF8Encoding Utf8=new UTF8Encoding(false);
    internal static string Official {
        get { return new[]{local+@"\Programs\Zed\Zed.exe",Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles)+@"\Zed\Zed.exe"}.FirstOrDefault(File.Exists); }
    }
    static void Save(string name,object value) {
        string path=Path.Combine(Root,name),temp=path+"."+Guid.NewGuid().ToString("N");
        File.WriteAllText(temp,new JavaScriptSerializer().Serialize(value),Utf8);
        try{
            for(int attempt=0;;attempt++){
                try{
                    if(File.Exists(path))File.Replace(temp,path,name=="state.json"?path+".bak":null);
                    else File.Move(temp,path);
                    return;
                }catch(IOException){
                    if(attempt>=(name=="progress.json"?3:7)||!File.Exists(temp))throw;
                    Thread.Sleep(15*(attempt+1));
                }
            }
        }finally{
            try{if(File.Exists(temp))File.Delete(temp);}catch(IOException){}
        }
    }
    internal static Selection State() {
        var file=Path.Combine(Root,"state.json");
        if(!File.Exists(file))return new Selection{schema=1,tabs=true,auto=true};
        var s=Feed.Read<Selection>(file);
        if(s==null||s.schema!=1)throw new InvalidDataException("管理ファイルが読み取れません。");
        if(s.current!=null)s.current.PathName();
        if(s.previous!=null)s.previous.PathName();
        return s;
    }
    internal static void Progress(string text,int percent=0,bool error=false){
        // A locked status file must not interrupt installation or undo a successful activation.
        try{Save("progress.json",new Note{text=text,percent=percent,error=error});}
        catch(IOException){if(percent==100)WriteLog(text);}
        catch(UnauthorizedAccessException){if(percent==100)WriteLog(text);}
    }
    internal static Note Status(){
        try{return Feed.Read<Note>(Path.Combine(Root,"progress.json"));}
        catch(IOException){return null;}
    }
    static string Quote(string path){
        if(path.Contains("\""))throw new ArgumentException("パスの形式が不正です。");
        return "\""+Regex.Replace(path,@"\\+$",m=>m.Value+m.Value)+"\"";
    }
    static bool Due(Selection s) {
        if(!s.tabs||s.current==null||!s.auto)return false;
        return DateTime.UtcNow-File.GetLastWriteTimeUtc(Path.Combine(Root,"checked"))>TimeSpan.FromHours(6);
    }
    internal static bool Busy(){
        try{
            using(File.Open(Path.Combine(Root,"update.lock"),FileMode.OpenOrCreate,FileAccess.ReadWrite,FileShare.None))return false;
        }catch(IOException){return true;}
    }
    internal static Process StartWorker(string cmd){
        if(!Commands.Contains(cmd))throw new ArgumentException(cmd);
        if(Busy())return null;
        return Process.Start(new ProcessStartInfo(Application.ExecutablePath,"--"+cmd){UseShellExecute=false,WorkingDirectory=Root,CreateNoWindow=true});
    }
    internal static void Auto(){
        try{if(Due(State()))StartWorker("auto");}
        catch(Exception){ /* A failed check must never interrupt an editing session. */ }
    }
    internal static void Launch(string path,bool onlyOfficial=false){
        var state=State();
        bool tabs=state.tabs&&!onlyOfficial;
        if(tabs&&state.current==null)throw new Exception("Zed Typst をインストールしてください。");
        string file=tabs?Path.Combine(state.current.PathName(),Feed.Editor):Official;
        if(!File.Exists(file))throw new FileNotFoundException(tabs?"「その他」から再インストールしてください。":"公式 Zed が見つかりません。");
        var start=new ProcessStartInfo(file){UseShellExecute=false,WorkingDirectory=Path.GetDirectoryName(file)};
        start.EnvironmentVariables.Remove("ZED_FORCE_CLI_MODE");
        if(tabs){
            start.EnvironmentVariables["WEBVIEW2_USER_DATA_FOLDER"]=Path.Combine(Data,"wv");
            start.EnvironmentVariables.Remove("ZED_SERVER_URL");
            start.Arguments="--user-data-dir "+Quote(Data);
        }
        if(!String.IsNullOrEmpty(path)){
            path=Path.GetFullPath(path);
            if(!File.Exists(path)&&!Directory.Exists(path))throw new FileNotFoundException(path);
            start.Arguments+=" "+Quote(path);
        }
        Process.Start(start);
        if(tabs)Auto();
    }
    static void CopyMissing(string source,string target){
        if(File.Exists(target))return;
        Directory.CreateDirectory(Path.GetDirectoryName(target));
        var tmp=target+"."+Guid.NewGuid().ToString("N")+".new";
        File.Copy(source,tmp);File.Move(tmp,target);
    }
    const string TypstKeys=
        "{\"context\":\"Editor && extension == typ\",\"bindings\":{\"ctrl-k v\":\"typst::OpenPreviewToTheSide\",\"f8\":\"typst::OpenPreviewToTheSide\"}}";
    const string MarkdownKeys=
        "{\"context\":\"Editor && (extension == md || extension == markdown || extension == mdwn || extension == mdc || extension == mdx)\","+
        "\"bindings\":{\"ctrl-k v\":\"markdown::OpenPreviewToTheSide\",\"f8\":\"markdown::OpenPreviewToTheSide\"}}";
    const string DefaultKeys="["+TypstKeys+","+MarkdownKeys+"]";

    // An older Manager installs this release before the new Manager runs.
    // Upgrade only the exact unmodified default once, on first launch.
    static void UpgradePreviewKeys(){
        var marker=Path.Combine(Root,"preview-keys-v2");
        if(File.Exists(marker))return;
        var file=Path.Combine(Data,@"config\keymap.json");
        try{
            if(File.Exists(file)&&(File.GetAttributes(file)&FileAttributes.ReparsePoint)==0&&
               new FileInfo(file).Length==Utf8.GetByteCount("["+TypstKeys+"]")&&
               File.ReadAllText(file)=="["+TypstKeys+"]"){
                var tmp=file+"."+Guid.NewGuid().ToString("N")+".new";
                try{
                    File.WriteAllText(tmp,DefaultKeys,Utf8);
                    if(File.ReadAllText(file)=="["+TypstKeys+"]")File.Replace(tmp,file,null);
                }finally{if(File.Exists(tmp))File.Delete(tmp);}
            }
            using(File.Open(marker,FileMode.CreateNew,FileAccess.Write,FileShare.None)){}
        }catch(IOException ex){WriteLog("Preview keys: "+ex.Message);}
         catch(UnauthorizedAccessException ex){WriteLog("Preview keys: "+ex.Message);}
    }
    static void Prepare(string dir,Package p){
        string config=Directory.CreateDirectory(Path.Combine(Data,"config")).FullName;
        var exe=Path.Combine(dir,@"runtime\tinymist.exe");
        var server=Path.Combine(Root,@"runtime\0.15.14\tinymist.exe");
        if(File.Exists(server)&&Feed.Hash(server)!=p.files["runtime/tinymist.exe"]){
            var temp=server+"."+Guid.NewGuid().ToString("N")+".new";
            File.Copy(exe,temp);File.Replace(temp,server,null);
        }else CopyMissing(exe,server);
        var ext=Path.Combine(Data,@"extensions\installed\typst");
        foreach(string key in p.files.Keys.Where(x=>x.StartsWith("runtime/typst/",StringComparison.Ordinal))){
            CopyMissing(Path.Combine(dir,key),Path.Combine(ext,key.Substring("runtime/typst/".Length)));
        }
        Thread.Sleep(40);
        CopyMissing(Path.Combine(dir,"typst-index.inc"),Path.Combine(Data,@"extensions\index.json"));
        var settings=Path.Combine(config,"settings.json");
        if(!File.Exists(settings)){
            var options=new {
                auto_update=false,auto_install_extensions=new {html=false},
                telemetry=new {diagnostics=false,metrics=false},format_on_save="off",
                lsp=new {tinymist=new {settings=new {exportPdf="never"},binary=new {path=server,arguments=new[]{"lsp"}}}}
            };
            Save(@"data\config\settings.json",options);
        }
        var keys=Path.Combine(config,"keymap.json");
        if(!File.Exists(keys))File.WriteAllText(keys,DefaultKeys,Utf8);
        CopyMissing(Path.Combine(dir,"example.typ"),Example);
        CopyMissing(Application.ExecutablePath,Path.Combine(Root,Feed.Program));
    }
    static void CheckEditor(string dir){
        var start=new ProcessStartInfo(Path.Combine(dir,Feed.Editor),"--foreground --dump-all-actions"){
            RedirectStandardOutput=true,UseShellExecute=false,WorkingDirectory=Path.Combine(dir,"app"),CreateNoWindow=true};
        start.EnvironmentVariables.Remove("ZED_FORCE_CLI_MODE");
        start.EnvironmentVariables["ZED_STATELESS"]="1";
        using(var proc=Process.Start(start)){
            var r=proc.StandardOutput.ReadToEndAsync();
            if(!proc.WaitForExit(90000)){proc.Kill();throw new TimeoutException("エディタの起動確認に失敗しました。");}
            if(proc.ExitCode!=0)throw new InvalidDataException("エディタを起動できません。");
            string list=r.GetAwaiter().GetResult();
            foreach(var action in new[]{"OpenPreviewToTheSide","TogglePreviewSync","RefreshPreview"})
                if(!list.Contains("typst::"+action))throw new InvalidDataException("タブ機能が不足しています。");
            if(!list.Contains("markdown::OpenPreviewToTheSide"))throw new InvalidDataException("Markdown プレビューが見つかりません。");
        }
    }
    static void ValidateSlot(Slot slot) {
        var dir=slot.PathName();
        if(Feed.Hash(Path.Combine(dir,"package.json"))!=slot.index)throw new InvalidDataException("管理ファイルが破損しています。");
        var p=Feed.Verify(dir,slot.tag);
        CheckEditor(dir);Prepare(dir,p);
    }
    static void WriteLog(string message){
        try{File.AppendAllText(Path.Combine(Root,"manager.log"),DateTime.Now.ToString("s")+" "+message+Environment.NewLine,Utf8);}
        catch(IOException){}
    }
    // No wildcards. Retire only files named by a previously verified, unmodified
    // manifest. User profiles and samples are outside all version directories.
    static void Retire(Slot slot){
        if(slot==null)return;
        try{
            var dir=slot.PathName();
            if((File.GetAttributes(dir)&FileAttributes.ReparsePoint)!=0||
               Feed.Hash(Path.Combine(dir,"package.json"))!=slot.index)return;
            var p=Feed.Read<Package>(Path.Combine(dir,"package.json"));
            foreach(var key in p.files.Keys){
                var file=Path.GetFullPath(Path.Combine(dir,key));
                if(!file.StartsWith(dir+"\\",StringComparison.OrdinalIgnoreCase))return;
                for(var d=Path.GetDirectoryName(file);d!=dir;d=Path.GetDirectoryName(d))
                    if((File.GetAttributes(d)&FileAttributes.ReparsePoint)!=0)return;
            }
            var checkedFiles=Feed.Verify(dir,slot.tag);
            var files=checkedFiles.files.Keys.Select(k=>Path.Combine(dir,k)).ToArray();
            foreach(var f in files)using(File.Open(f,FileMode.Open,FileAccess.ReadWrite,FileShare.None)){}
            foreach(var f in files)File.Delete(f);
            File.Delete(Path.Combine(dir,"package.json"));
            foreach(var d in Directory.GetDirectories(dir,"*",SearchOption.TopDirectoryOnly)){
                if((File.GetAttributes(d)&FileAttributes.ReparsePoint)==0&&!Directory.EnumerateFileSystemEntries(d).Any())Directory.Delete(d);
            }
            if(!Directory.EnumerateFileSystemEntries(dir).Any())Directory.Delete(dir);
        }catch(Exception){WriteLog("A previous version is still in use. Kept "+slot.directory);}
    }
    internal static string UpdateMessage(string before,string after,string nextManager){
        bool editor=before!=after,manager=nextManager!=AppVersion;
        if(editor&&manager)return "Zed 本体 "+after+" と Manager "+nextManager+" に更新しました。";
        if(manager)return "Manager を "+nextManager+" に更新しました。開き直すと反映されます。";
        if(editor)return "次のエディタ起動から Zed 本体 "+after+" を使用します。";
        return "Zed Typst の更新が完了しました。";
    }
    static void Update(Selection s,string cmd) {
        if(cmd=="auto"&&!Due(s))return;
        if(cmd=="auto")File.WriteAllText(Path.Combine(Root,"checked"),"");
        Progress("更新を確認中…",2);
        var release=Feed.Latest();
        var asset=Feed.Validate(release);
        var m=Feed.Tag.Match(release.tag_name);
        if(s.current!=null){
            if(s.current.tag==release.tag_name&&cmd!="repair"){
                File.WriteAllText(Path.Combine(Root,"checked"),"");
                Progress("エディタと Manager は最新版です。",100);return;
            }
            if(new Version(m.Groups[1].Value)<new Version(s.current.Version())||
                (s.current.tag!=release.tag_name&&long.Parse(m.Groups[2].Value)<=s.current.Revision()))
                throw new InvalidDataException("古いリリースへの自動切り替えを停止しました。");
        }
        string slotId=Guid.NewGuid().ToString("N").Substring(0,16);
        var dir=Path.Combine(Root,"versions",slotId);
        var archive=Path.Combine(Root,"download-"+slotId+".tmp");
        try{
            Progress("Zed Typst をダウンロード中…",4);
            Feed.Download(asset,archive);
            if(Directory.Exists(dir))throw new IOException("同じ保存先が存在します。");
            var p=Feed.Extract(archive,dir,release);
            Progress("エディタを確認中…",97);
            CheckEditor(dir);
            string nextManager=AssemblyName.GetAssemblyName(Path.Combine(dir,Feed.Program)).Version.ToString(3);
            Prepare(dir,p);
            var old=s.previous;
            s.previous=s.current;
            s.current=new Slot{tag=p.tag,directory=slotId,manager=p.files[Feed.Program],index=Feed.Hash(Path.Combine(dir,"package.json"))};
            if(cmd=="install")s.tabs=true;
            Save("state.json",s);
            if(s.previous==null)EnsureShortcuts();
            File.WriteAllText(Path.Combine(Root,"checked"),"");
            Progress(s.previous==null?"エディタをインストールしました。":
                cmd=="repair"?"再インストールが完了しました。":
                UpdateMessage(s.previous.Version(),p.version,nextManager),100);
            WriteLog("Activated "+p.tag+" "+asset.digest);
            Retire(old);
        }finally{if(File.Exists(archive))File.Delete(archive);}
    }
    static int Run(string cmd){
        FileStream guard;
        try{guard=File.Open(Path.Combine(Root,"update.lock"),FileMode.OpenOrCreate,FileAccess.ReadWrite,FileShare.None);}
        catch(IOException){return 20;}
        using(guard){
            var s=State();
            switch(cmd){
                case "pause":case "resume":
                    s.auto=cmd=="resume";Save("state.json",s);
                    Progress(s.auto?"自動更新を再開しました。":"自動更新を一時停止しました。");break;
                case "official":
                    if(Official==null)throw new FileNotFoundException("公式 Zed が見つかりません。");
                    s.tabs=false;Save("state.json",s);Progress("公式 Zed に切り替えました。");break;
                case "tabs":
                    if(s.current==null)throw new Exception("Zed Typst が未インストールです。");
                    ValidateSlot(s.current);s.tabs=true;Save("state.json",s);Progress("Zed Typst に切り替えました。");break;
                case "rollback":
                    if(s.previous==null)throw new Exception("前の版がありません。");
                    Progress("前の版を確認中…",30);
                    ValidateSlot(s.previous);
                    var old=s.current;s.current=s.previous;s.previous=old;s.auto=false;s.tabs=true;
                    Save("state.json",s);Progress("前の版に戻しました。自動更新は一時停止中です。");break;
                default:Update(s,cmd);break;
            }
        }
        return 0;
    }
    static string ShortcutFolder(bool desktop){
#if TEST
        return Directory.CreateDirectory(Path.Combine(Root,desktop?"Desktop":"Programs")).FullName;
#else
        string folder=Environment.GetFolderPath(desktop?Environment.SpecialFolder.DesktopDirectory:Environment.SpecialFolder.Programs);
        if(String.IsNullOrEmpty(folder))throw new DirectoryNotFoundException("ショートカットの保存先が見つかりません。");
        return folder;
#endif
    }
    static void CreateShortcut(bool desktop,bool manage,bool automatic){
        string linkPath=Path.Combine(ShortcutFolder(desktop),manage?"Zed Typst Manager.lnk":"Zed Typst.lnk");
        if(File.Exists(linkPath)){
            if(automatic)return;
            throw new IOException("同名のショートカットが既にあります。");
        }
        dynamic sh=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic link=sh.CreateShortcut(linkPath);
        string resource=manage?"manager.ico":"editor.ico";
        string icon=Path.Combine(Root,resource);
        if(!File.Exists(icon)){
            using(var source=typeof(Manager).Assembly.GetManifestResourceStream(resource))
            using(var file=new FileStream(icon,FileMode.CreateNew,FileAccess.Write))source.CopyTo(file);
        }
        link.IconLocation=icon+",0";link.Description=manage?"更新と設定":"エディタを直接起動";
        link.TargetPath=Path.Combine(Root,Feed.Program);link.Arguments=manage?"--manager":"--launch";
        link.WorkingDirectory=Root;link.Save();
    }
    internal static void Shortcut(){CreateShortcut(true,false,false);}
    static void EnsureShortcuts(){
        // One migration for existing installations. Respect removed shortcuts on later launches.
        var marker=Path.Combine(Root,"shortcuts-v1");
        if(File.Exists(marker))return;
        try{
            using(File.Open(marker,FileMode.CreateNew,FileAccess.Write,FileShare.None)){}
        }catch(IOException){return;}catch(UnauthorizedAccessException){return;}
        foreach(string kind in new[]{"desktop","editor","manager"}){
            try{CreateShortcut(kind=="desktop",kind=="manager",true);}
            catch(Exception ex){WriteLog("Shortcut "+kind+" "+ex.Message);}
        }
    }
    internal static bool OpenEditor(string flag) {
        if(String.IsNullOrEmpty(flag)||flag=="--manager")return false;
        return flag=="--launch"||flag=="--sample"||File.Exists(flag)||Directory.Exists(flag);
    }
    [STAThread]
    static int Main(string[] args){
        var flag=args.Length>0?args[0]:"";
        // CI runs the actual release binary against the public feed without installing.
        if(flag=="--check-feed"){
            try{Feed.Validate(Feed.Latest());return 0;}
            catch(Exception e){Console.Error.WriteLine(e.GetBaseException().Message);return 1;}
        }
        bool worker=flag.StartsWith("--")&&Commands.Contains(flag.Substring(2));
        try{
            Directory.CreateDirectory(Root);
            var s=State();
#if !TEST
            // A tiny stable launcher follows the same verified release pointer
            // as the editor. Never replace an executable that may still be running.
            if(s.current!=null){
                string active=Path.Combine(s.current.PathName(),Feed.Program);
                if(!String.Equals(active,Application.ExecutablePath,StringComparison.OrdinalIgnoreCase)&&File.Exists(active)&&
                   Feed.Hash(active)==s.current.manager && Feed.Hash(Application.ExecutablePath)!=s.current.manager){
                    using(var next=Process.Start(new ProcessStartInfo(active,String.Join(" ",args.Select(Quote))){UseShellExecute=false})){
                        if(worker){next.WaitForExit();return next.ExitCode;}
                        return 0;
                    }
                }
            }
#endif
            if(worker)return Run(flag.Substring(2));
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            if(s.current!=null){
                EnsureShortcuts();
                UpgradePreviewKeys();
                if(OpenEditor(flag)){
                    Launch(flag=="--sample"?Example:flag=="--launch"?(args.Length>1?args[1]:null):flag);
                    return 0;
                }
            }
            Application.Run(new MainForm());
            return 0;
        }catch(Exception e){
            string message=e.GetBaseException().Message;
            if(worker){
                try{Progress(message,error:true);WriteLog(flag+" "+message);}catch(Exception){}
            }else MessageBox.Show(message,"Zed Typst Manager",MessageBoxButtons.OK,MessageBoxIcon.Warning);
            return 1;
        }
    }
}
