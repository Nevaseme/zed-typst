// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;

#if SETUP
[assembly: AssemblyTitle("Zed Typst Setup")]
#else
[assembly: AssemblyTitle("Zed Typst Manager")]
#endif
[assembly: AssemblyProduct("Zed Typst")]
[assembly: AssemblyVersion("2.6.2.0")]
// csc.exe does not emit this attribute automatically. Let Windows negotiate TLS.
[assembly: System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]

internal sealed class Slot {
    public bool picked {get;set;}
    public string tag {get;set;}
    public string directory {get;set;}
    public string manager {get;set;}
    public string managerVersion {get;set;}
    public string index {get;set;}
    public string PathName(){
        if(!Feed.Tag.IsMatch(tag??"") || !Regex.IsMatch(directory??"",@"\A[0-9a-f]{16}\z") ||
           !Regex.IsMatch(manager??"",@"\A[0-9a-f]{64}\z")||!Regex.IsMatch(index??"",@"\A[0-9a-f]{64}\z"))
            throw new InvalidDataException(I18n.T("管理ファイルを確認してください。","Check the installation records."));
        return Path.Combine(Manager.InstallDir,"versions",directory);
    }
    public string Version(){return Feed.Tag.Match(tag).Groups[1].Value;}
    public long Revision(){return long.Parse(Feed.Tag.Match(tag).Groups[2].Value);}
}
internal sealed class Selection {
    public string installDir {get;set;}
    public string officialPath {get;set;}
    public int schema {get;set;}
    public Slot current {get;set;}
    public Slot previous {get;set;}
    public bool usePrevious {get;set;}
    public Slot Active(){return usePrevious?previous:current;}
    public bool tabs {get;set;}
    public bool auto {get;set;}
}
internal sealed class Note {
    public string text {get;set;}
    public int percent {get;set;}
    public bool error {get;set;}
}
internal static partial class Manager {
    internal static readonly string AppVersion=typeof(Manager).Assembly.GetName().Version.ToString(3);
    static readonly string local=Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
#if TEST
    internal static readonly string Root=Environment.GetEnvironmentVariable("ZTM_TEST_ROOT");
#else
    internal static readonly string Root=Path.Combine(local,"ZedTypst");
#endif
    // Profiles, flags and the recovery record remain local to the Windows user.
    // InstallDir is pinned at initial install, never inferred from a download.
    internal static string InstallDir {get;private set;}
    internal static readonly string Data=Path.Combine(Root,"data");
    internal static readonly string Example=Path.Combine(Root,"sample","main.typ");
    static readonly string[] Commands="install update repair auto rollback official tabs pause resume integrate import-profile finish install-here".Split(' ');
    static readonly UTF8Encoding Utf8=new UTF8Encoding(false);
    internal static string Official {
        get {
#if TEST
            return File.Exists(InstallPath)?InstallPath:null;
#else
            return new[]{InstallPath,Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles)+@"\Zed\Zed.exe"}.FirstOrDefault(File.Exists);
#endif
        }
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
    static string ProgramPath(string value){
        if(String.IsNullOrEmpty(value))return Root; // pre-2.4 installation
        if(!Regex.IsMatch(value,@"\A[A-Za-z]:[\\/]")||value.IndexOf(':',2)>=0)
            throw new IOException(I18n.T("ローカルドライブのフォルダーを指定してください。","Choose a folder on a local drive."));
        var path=Path.GetFullPath(value).TrimEnd('\\','/');
        if(path.Length<4 || path.Split('\\').Skip(1).Any(x=>x.EndsWith(" ")||x.EndsWith(".")))
            throw new IOException(I18n.T("インストール先のパスを確認してください。","Check the installation path."));
        return path;
    }
    static string NewDestination(string value){
        if(String.IsNullOrWhiteSpace(value))throw new IOException(I18n.T("保存先を選択してください。","Choose an installation folder."));
        var path=ProgramPath(value.Trim());
        if(String.Equals(path,Root,StringComparison.OrdinalIgnoreCase))return Root;
        if(new DriveInfo(Path.GetPathRoot(path)).DriveType!=DriveType.Fixed)
            throw new IOException(I18n.T("内蔵ドライブを選択してください。","Choose a fixed local drive."));
        foreach(var reserved in new[]{Root,Recovery,Path.GetDirectoryName(InstallPath)}){
            if(path.Equals(reserved,StringComparison.OrdinalIgnoreCase)||path.StartsWith(reserved+"\\",StringComparison.OrdinalIgnoreCase))
                throw new IOException(I18n.T("既定の保存先か、別の空のフォルダーを選んでください。","Choose the default location or a different empty folder."));
        }
        for(var d=new DirectoryInfo(path);d!=null;d=d.Parent){
            if(d.Exists&&(d.Attributes&FileAttributes.ReparsePoint)!=0)
                throw new IOException(I18n.T("リンク先のフォルダーには導入できません。","Choose a location without directory links."));
        }
        if(File.Exists(path)||(Directory.Exists(path)&&Directory.EnumerateFileSystemEntries(path).Any()))
            throw new IOException(I18n.T("空のフォルダーを選んでください。","Choose an empty installation folder."));
        Directory.CreateDirectory(path);
        using(new FileStream(Path.Combine(path,Guid.NewGuid().ToString("N")+".tmp"),FileMode.CreateNew,FileAccess.Write,FileShare.None,4096,FileOptions.DeleteOnClose)){}
        return path;
    }
    internal static Selection State() {
        var file=Path.Combine(Root,"state.json");
        if(!File.Exists(file)){
            InstallDir=Integrated?ProgramPath(ReadIntegration().installDir):Root;
            return new Selection{schema=1,tabs=true,auto=true,installDir=InstallDir};
        }
        var s=Feed.Read<Selection>(file);
        if(s==null||s.schema!=1)throw new InvalidDataException(I18n.T("管理ファイルが読み取れません。","Cannot read the installation records."));
        InstallDir=ProgramPath(s.installDir);
        rememberedEditor=s.officialPath;
        if(s.current!=null)s.current.PathName();
        if(s.previous!=null)s.previous.PathName();
        if(s.usePrevious && (s.current==null||s.previous==null))throw new InvalidDataException("Invalid selection");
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
        if(path.Contains("\""))throw new ArgumentException(I18n.T("パスの形式が不正です。","Invalid path."));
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
    static bool Allowed(string cmd){
        return Commands.Contains(cmd)||(cmd.StartsWith("select-",StringComparison.Ordinal)&&Feed.Tag.IsMatch(cmd.Substring(7)));
    }
#if SETUP
    internal static Process StartInstall(string path,bool here,bool repair,string editor){
        if(Busy())throw new IOException(I18n.T("別の更新処理が進行中です。","Another update is running."));
        string args=repair?"--setup-repair":(here?"--install-here ":"--install ")+Quote(path)+(here&&editor!=null?" "+Quote(editor):"");
        return Process.Start(new ProcessStartInfo(Application.ExecutablePath,args){UseShellExecute=false,WorkingDirectory=Root,CreateNoWindow=true});
    }
    internal static bool MissingManager(){
        var current=State().current;
        if(current==null)return Integrated;
        if(!File.Exists(Controller))return true;
        return !String.IsNullOrEmpty(current.managerVersion)&&Feed.Hash(Controller)!=current.manager;
    }
    internal static int RestoreFromSetup(){
        if(!Integrated)throw new InvalidOperationException("No integration record");
        return Run("official");
    }
    internal static void OpenManager(){
        var current=State().current;
        if(current==null)throw new IOException("Missing installation");
        string file=String.IsNullOrEmpty(current.managerVersion)?CheckedController(current):Controller;
        if(Feed.Hash(file)!=current.manager)throw new IOException(Changed);
        Process.Start(new ProcessStartInfo(file,"--manager"){UseShellExecute=false,WorkingDirectory=Root});
    }
#endif
    internal static Process StartWorker(string cmd,string editor=null){
        if(!Allowed(cmd))throw new ArgumentException(cmd);
        if(Busy())return null;
#if TEST
        string file=Application.ExecutablePath;
#else
        var current=State().current;
        string file=Controller;
        if(current==null||Feed.Hash(file)!=current.manager)throw new IOException(Changed);
#endif
        return Process.Start(new ProcessStartInfo(file,"--"+cmd+(editor==null?"":" "+Quote(editor))){UseShellExecute=false,WorkingDirectory=Root,CreateNoWindow=true});
    }
    internal static void Auto(){
        try{if(Due(State()))StartWorker("auto");}
        catch(Exception){ /* A failed check must never interrupt an editing session. */ }
    }
    internal static void Launch(string path,bool onlyOfficial=false){
        var state=State();
        bool tabs=state.tabs&&!onlyOfficial;
        if(tabs&&state.current==null)throw new Exception(I18n.T("Zed Typst をインストールしてください。","Install Zed Typst first."));
        if(Integrated&&(!tabs||!File.Exists(InstallPath)))throw new IOException(I18n.T("まず公式 Zed に戻してください。","Restore official Zed first."));
        string file=tabs?(Integrated?InstallPath:Path.Combine(state.Active().PathName(),Feed.Editor)):Official;
        if(!tabs&&file!=null&&file==rememberedEditor&&file!=StandardPath){CheckPaths();CheckOfficial();}
        if(!File.Exists(file))throw new FileNotFoundException(tabs?I18n.T("「その他」から再インストールしてください。","Choose Reinstall under More."):I18n.T("公式 Zed が見つかりません。","Official Zed was not found."));
        var start=new ProcessStartInfo(file){UseShellExecute=false,WorkingDirectory=Path.GetDirectoryName(file)};
        start.EnvironmentVariables.Remove("ZED_FORCE_CLI_MODE");
        start.EnvironmentVariables.Remove("ZED_TYPST_MANAGED");
        if(tabs){
            start.EnvironmentVariables["ZED_TYPST_MANAGED"]="1";
            start.EnvironmentVariables.Remove("ZED_SERVER_URL");
            start.Arguments="--user-data-dir "+Quote(Integrated?ProfilePath(ReadIntegration()):Data);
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
        var tmp=Path.Combine(Path.GetDirectoryName(target),Path.GetRandomFileName());
        File.Copy(source,tmp);
        try{File.Move(tmp,target);}finally{if(File.Exists(tmp))File.Delete(tmp);}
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
        var server=Path.Combine(InstallDir,@"runtime\0.15.14\tinymist.exe");
        if(File.Exists(server)&&Feed.Hash(server)!=p.files["runtime/tinymist.exe"]){
            var temp=server+"."+Guid.NewGuid().ToString("N")+".new";
            File.Copy(exe,temp);File.Replace(temp,server,null);
        }else CopyMissing(exe,server);
        PrepareTypst(Data,dir,p);
        if(Integrated){
            var meta=ReadIntegration();
            var profile=ProfilePath(meta);
            if(profile!=Data){
                if(!Directory.Exists(profile))ImportProfile(meta);
                PrepareTypst(profile,dir,p);
            }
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
    }
    static void CheckEditor(string dir){
        var start=new ProcessStartInfo(Path.Combine(dir,Feed.Editor),"--foreground --dump-all-actions"){
            RedirectStandardOutput=true,UseShellExecute=false,WorkingDirectory=Path.Combine(dir,"app"),CreateNoWindow=true};
        start.EnvironmentVariables.Remove("ZED_FORCE_CLI_MODE");
        start.EnvironmentVariables["ZED_STATELESS"]="1";
        using(var proc=Process.Start(start)){
            var r=proc.StandardOutput.ReadToEndAsync();
            if(!proc.WaitForExit(90000)){proc.Kill();throw new TimeoutException(I18n.T("エディタの起動確認に失敗しました。","Editor startup check timed out."));}
            if(proc.ExitCode!=0)throw new InvalidDataException(I18n.T("エディタを起動できません。","The editor could not start."));
            string list=r.GetAwaiter().GetResult();
            foreach(var action in new[]{"OpenPreviewToTheSide","TogglePreviewSync","RefreshPreview"})
                if(!list.Contains("typst::"+action))throw new InvalidDataException(I18n.T("タブ機能が不足しています。","Typst preview commands are missing."));
            if(!list.Contains("markdown::OpenPreviewToTheSide"))throw new InvalidDataException(I18n.T("Markdown プレビューが見つかりません。","Markdown preview is missing."));
        }
    }
    static string Controller {get{return Path.Combine(InstallDir,Feed.Program);}}
    static Version ControllerVersion(Slot slot){
        return String.IsNullOrEmpty(slot.managerVersion)?AssemblyNameForSlot(slot.PathName()):new Version(slot.managerVersion);
    }
    static string CheckedController(Slot slot){
        var dir=slot.PathName();
        var index=Path.Combine(dir,"package.json");
        if((File.GetAttributes(Path.GetDirectoryName(dir))&FileAttributes.ReparsePoint)!=0||
           (File.GetAttributes(dir)&FileAttributes.ReparsePoint)!=0||Feed.Hash(index)!=slot.index)throw new IOException(Changed);
        var p=Feed.Read<Package>(index);
        var path=Path.Combine(dir,Feed.Program);
        if(p.tag!=slot.tag||p.files[Feed.Program]!=slot.manager||
           (File.GetAttributes(path)&FileAttributes.ReparsePoint)!=0||Feed.Hash(path)!=slot.manager)throw new IOException(Changed);
        return path;
    }
    static bool CleanControllers(Selection s){
        bool done=true;
        if(s.current==null||!File.Exists(Controller)||Feed.Hash(Controller)!=s.current.manager)return true;
        foreach(var slot in new[]{s.current,s.previous}){
            if(slot==null||String.IsNullOrEmpty(slot.managerVersion)||!File.Exists(Path.Combine(slot.PathName(),Feed.Program)))continue;
            try{File.Delete(CheckedController(slot));}
            catch(IOException){done=false;}
            catch(UnauthorizedAccessException){done=false;}
        }
        foreach(string file in Directory.EnumerateFiles(InstallDir,".manager-*.retired")){
            var match=Regex.Match(Path.GetFileName(file),@"\A\.manager-([a-f0-9]{64})-[a-f0-9]{32}\.retired\z");
            if(!match.Success)continue;
            try{
                if((File.GetAttributes(file)&FileAttributes.ReparsePoint)==0&&Feed.Hash(file)==match.Groups[1].Value)File.Delete(file);
            }catch(IOException){done=false;}
            catch(UnauthorizedAccessException){done=false;}
        }
        return done;
    }
    static bool retryCleanup;
    static void Tidy(Selection s){
        try{retryCleanup=!CleanControllers(s);}
        catch(Exception e){WriteLog("Manager cleanup deferred: "+e.Message);}
    }
    // Keep the controller selected by the newest release, independently of
    // which editor is active. Save the state before removing verified copies.
    static void CommitManager(Selection s,string download=null){
        var slot=s.current;
        string old=File.Exists(Controller)?Feed.Hash(Controller):null;
        foreach(var entry in new[]{slot,s.previous}){
            if(entry==null||!String.IsNullOrEmpty(entry.managerVersion))continue;
            try{
                var source=old==entry.manager?Controller:download!=null&&entry==slot?download:CheckedController(entry);
                entry.managerVersion=AssemblyName.GetAssemblyName(source).Version.ToString();
            }
            catch(Exception){if(entry==slot)throw;}
        }
        string backup=null;
        bool changed=old!=slot.manager;
        if(changed){
            string source=download??CheckedController(slot);
            if(Feed.Hash(source)!=slot.manager)throw new IOException(Changed);
            string temp=Controller+"."+Guid.NewGuid().ToString("N")+".tmp";
            try{
                File.Copy(source,temp);
                if(Feed.Hash(temp)!=slot.manager)throw new IOException(Changed);
                if(old==null)File.Move(temp,Controller);
                else{
                    if((File.GetAttributes(Controller)&FileAttributes.ReparsePoint)!=0||
                       FileVersionInfo.GetVersionInfo(Controller).ProductName!="Zed Typst"||
                       AssemblyName.GetAssemblyName(Controller).Name!="Zed-Typst-Manager")throw new IOException(Changed);
                    backup=Path.Combine(InstallDir,".manager-"+old+"-"+Guid.NewGuid().ToString("N")+".retired");
                    File.Replace(temp,Controller,backup);
                }
            }finally{if(File.Exists(temp))File.Delete(temp);}
        }
        try{Save("state.json",s);}
        catch{
            if(backup!=null)File.Replace(backup,Controller,null);
            else if(changed&&File.Exists(Controller)&&Feed.Hash(Controller)==slot.manager)File.Delete(Controller);
            throw;
        }
        Tidy(s);
    }
    static void RestoreManager(Selection s){
        var slot=s.current;
        if(File.Exists(Path.Combine(slot.PathName(),Feed.Program))){
            // Pre-2.5 Managers still require their original package layout.
            if(AssemblyNameForSlot(slot.PathName())<new Version(2,5,0,0))CopyMissing(CheckedController(slot),Controller);
            else CommitManager(s);
        }
        else{
            var release=Feed.ByTag(slot.tag);
            var asset=release.assets.Single(a=>a.name==Feed.Program);
            if(asset.digest!="sha256:"+slot.manager)throw new IOException(Changed);
            string temp=Controller+"."+Guid.NewGuid().ToString("N")+".download";
            try{
                Feed.Download(asset,temp);
                CommitManager(s,temp);
            }finally{if(File.Exists(temp))File.Delete(temp);}
        }
        CreateShortcut(false,true,true);
        Progress(I18n.T("Manager を復元しました。","Manager restored."),100);
    }
    static void ValidateSlot(Slot slot) {
        var dir=slot.PathName();
        if(Feed.Hash(Path.Combine(dir,"package.json"))!=slot.index)throw new InvalidDataException(I18n.T("管理ファイルが破損しています。","Damaged installation records."));
        var p=Feed.Verify(dir,slot.tag,slot.manager);
        if(Integrated&&ControllerVersion(slot)<IntegrationMinimum)throw new IOException(SeparateOnly);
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
            var checkedFiles=Feed.Verify(dir,slot.tag,slot.manager);
            var files=checkedFiles.files.Keys.Where(k=>k!=Feed.Program||File.Exists(Path.Combine(dir,k))).Select(k=>Path.Combine(dir,k)).ToArray();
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
        if(editor&&manager)return I18n.T("Zed 本体 ","Zed ")+after+I18n.T(" と Manager "," and Manager ")+nextManager+I18n.T(" に更新しました。"," installed.");
        if(manager)return "Manager "+nextManager+I18n.T(" に更新済み。次回起動から反映されます。"," installed. Reopen Manager to use it.");
        if(editor)return I18n.T("次のエディタ起動から Zed 本体 ","The next launch will use Zed ")+after+I18n.T(" を使用します。",".");
        return I18n.T("Zed Typst の更新が完了しました。","Zed Typst updated.");
    }
    static void Update(Selection s,string cmd) {
        if(cmd=="auto"&&!Due(s))return;
        if(cmd=="auto")File.WriteAllText(Path.Combine(Root,"checked"),"");
        Progress(I18n.T("更新を確認中…","Checking for updates…"),2);
        bool select=cmd.StartsWith("select-",StringComparison.Ordinal);
        if(select&&s.current==null)throw new InvalidOperationException("Install first");
        var release=select?Feed.ByTag(cmd.Substring(7)):Feed.Latest();
        var asset=Feed.Validate(release);
        var m=Feed.Tag.Match(release.tag_name);
        if(s.current!=null){
            if(select||(s.usePrevious&&s.current.tag==release.tag_name&&cmd!="repair")){
                if(s.current.tag==release.tag_name||(s.previous!=null&&s.previous.tag==release.tag_name)){
                    Choose(s,s.current.tag!=release.tag_name,select);
                    return;
                }
            }
            if(s.current.tag==release.tag_name&&cmd!="repair"){
                File.WriteAllText(Path.Combine(Root,"checked"),"");
                Progress(I18n.T("エディタと Manager は最新版です。","Editor and Manager are up to date."),100);return;
            }
            if(!select&&(new Version(m.Groups[1].Value)<new Version(s.current.Version())||
                (s.current.tag!=release.tag_name&&long.Parse(m.Groups[2].Value)<=s.current.Revision())))
                throw new InvalidDataException(I18n.T("古いリリースへの自動切り替えを停止しました。","Automatic downgrade blocked."));
        }
        string slotId=Guid.NewGuid().ToString("N").Substring(0,16);
        var dir=Path.Combine(InstallDir,"versions",slotId);
        var archive=Path.Combine(InstallDir,"download-"+slotId+".tmp");
        var update=archive+".update";
        try{
            Asset delta=null;
            if(cmd!="repair"&&s.current!=null){
                try{delta=Feed.TryUpdate(release,s.current,update);}
                catch(Exception e){WriteLog("Update unavailable, fetching full package: "+e.GetBaseException().Message);}
            }
            if(delta==null){
                Progress(I18n.T("Zed Typst をダウンロード中…","Downloading Zed Typst…"),4);
                Feed.Download(asset,archive);
            }
            if(Directory.Exists(dir))throw new IOException(I18n.T("同じ保存先が存在します。","Destination already exists."));
            var p=Feed.Extract(delta==null?archive:update,dir,release,delta==null?null:s.current.PathName());
            Progress(I18n.T("エディタを確認中…","Checking editor…"),97);
            CheckEditor(dir);
            Version version=AssemblyNameForSlot(dir);
            string nextManager=version.ToString(3);
            if(Integrated&&version<IntegrationMinimum)
                throw new IOException(SeparateOnly);
            Prepare(dir,p);
            Slot before=s.Active();
            var next=new Slot{tag=p.tag,directory=slotId,manager=p.files[Feed.Program],managerVersion=version.ToString(),index=Feed.Hash(Path.Combine(dir,"package.json"))};
            Slot old;
            if(select&&next.Revision()<s.current.Revision()){
                old=s.previous;
                next.picked=true;
                s.previous=next;s.usePrevious=true;
            }else{
                old=s.usePrevious?s.current:s.previous;
                s.previous=before;
                s.current=next;s.usePrevious=false;
            }
            if(select){s.auto=false;s.tabs=true;}
            if(cmd=="install")s.tabs=true;
            Commit(s);
            if(before==null){
                try{if(cmd=="install-here")InstallInPlace(s);}
                finally{EnsureShortcuts();}
            }
            if(cmd=="repair")CreateShortcut(false,true,true);
            File.WriteAllText(Path.Combine(Root,"checked"),"");
            Progress(Pending?RestartMessage:select?SelectedMessage:cmd=="install-here"?I18n.T("既存の Zed に導入しました。","Installed in the existing Zed folder."):before==null?I18n.T("エディタをインストールしました。","Editor installed."):
                cmd=="repair"?I18n.T("再インストールが完了しました。","Reinstalled."):
                UpdateMessage(before.Version(),p.version,nextManager),100);
            WriteLog("Activated "+p.tag+" "+(delta==null?"full ":"delta ")+(delta??asset).digest);
            if(!Pending||old==null||old.directory!=ReadIntegration().slot)Retire(old);
        }finally{
            if(File.Exists(archive))File.Delete(archive);
            if(File.Exists(update))File.Delete(update);
        }
    }
    static string SelectedMessage {get{return I18n.T("版を切り替えました。自動更新は一時停止中です。","Version selected. Automatic updates paused.");}}
    static void Choose(Selection s,bool previous,bool pause){
        s.usePrevious=previous;
        s.tabs=true;
        if(pause)s.auto=false;
        ValidateSlot(s.Active());
        Commit(s);
        Progress(Pending?RestartMessage:pause?SelectedMessage:I18n.T("最新版に戻しました。","Latest version selected."),100);
    }
    static int Run(string cmd,string destination=null,string editor=null){
        FileStream guard;
        try{guard=File.Open(Path.Combine(Root,"update.lock"),FileMode.OpenOrCreate,FileAccess.ReadWrite,FileShare.None);}
        catch(IOException){return 20;}
        using(guard){
            var s=State();
            if(editor!=null){
                if(Integrated||(cmd!="install-here"&&cmd!="integrate"))throw new IOException(Changed);
                selectedEditor=LocalEditor(editor);
            }else if(Integrated)selectedEditor=InstallPath;
            if(Integrated&&(!File.Exists(Record)||!File.Exists(Marker)))ProtectOriginal();
            if(cmd=="protect")return 0;
            if(cmd=="tidy"){Tidy(s);return 0;}
            if(cmd=="consolidate"){
                if(s.current!=null&&String.IsNullOrEmpty(s.current.managerVersion))CommitManager(s);
                else Tidy(s);
                return 0;
            }
            if(cmd=="setup-repair"){
                if(s.current==null&&!Integrated)throw new IOException("No installation to repair");
                Directory.CreateDirectory(InstallDir);
                if(s.current!=null&&!File.Exists(Controller)&&File.Exists(Path.Combine(s.current.PathName(),Feed.Editor))){
                    RestoreManager(s);return 0;
                }
                cmd="repair";
            }
            if(cmd=="install"||cmd=="install-here"){
                if(s.current!=null||Integrated)throw new InvalidOperationException(I18n.T("すでに導入済みです。","Already installed."));
                InstallDir=NewDestination(destination??Root);
                s.installDir=InstallDir;
            }
            if(Pending&&cmd!="repair"&&cmd!="official"&&cmd!="pause"&&cmd!="resume"){
                try{
                    if(!Finish(s,cmd=="finish")){Progress(RestartMessage,100);return 0;}
                }catch(Exception err){
                    if(cmd!="finish-now")throw;
                    Progress(err.GetBaseException().Message,error:true);return 1;
                }
            }
            switch(cmd){
                case "finish":case "finish-now":break;
                case "install-here":
                    if(s.current!=null||Integrated)throw new InvalidOperationException("Already installed");
                    if(!ConfirmIntegration()){Progress(I18n.T("キャンセルしました。","Cancelled."),100);break;}
                    CheckAvailable();Update(s,cmd);break;
                case "import-profile":
                    ImportLegacyProfile(s);
                    Progress(I18n.T("公式 Zed の設定を取り込みました。","Imported settings from Zed."),100);break;
                case "integrate":
                    if(s.current==null||Integrated)throw new InvalidOperationException("Invalid installation state");
                    if(!ConfirmIntegration()){Progress(I18n.T("キャンセルしました。","Cancelled."),100);break;}
                    ValidateSlot(s.Active());InstallInPlace(s);Progress(I18n.T("既存の Zed に導入しました。","Installed in the existing Zed folder."),100);break;
                case "pause":case "resume":
                    s.auto=cmd=="resume";Save("state.json",s);
                    Progress(s.auto?I18n.T("自動更新を再開しました。","Automatic updates resumed."):I18n.T("自動更新を一時停止しました。","Automatic updates paused."));break;
                case "official":
                    if(Official==null)throw new FileNotFoundException(I18n.T("公式 Zed が見つかりません。","Official Zed was not found."));
                    if(Integrated){
                        s.officialPath=InstallPath;
                        if(!RestoreOfficial()){Progress(I18n.T("キャンセルしました。","Cancelled."),100);return 0;}
                    }
                    s.tabs=false;Save("state.json",s);Progress(I18n.T("公式 Zed に切り替えました。","Switched to official Zed."));break;
                case "tabs":
                    if(s.current==null)throw new Exception(I18n.T("Zed Typst が未インストールです。","Zed Typst is not installed."));
                    ValidateSlot(s.Active());s.tabs=true;Save("state.json",s);Progress(I18n.T("Zed Typst に切り替えました。","Switched to Zed Typst."));break;
                case "rollback":
                    if(s.previous==null)throw new Exception(I18n.T("前の版がありません。","No previous version available."));
                    Progress(I18n.T("前の版を確認中…","Checking previous version…"),30);
                    // Keep the newer controller when the older build predates version selection.
                    if(s.previous.picked||s.usePrevious||Integrated||
                       s.previous.manager!=s.current.manager||ControllerVersion(s.previous)<typeof(Manager).Assembly.GetName().Version)
                        Choose(s,!s.usePrevious,true);
                    else{
                        ValidateSlot(s.previous);
                        var old=s.current;s.current=s.previous;s.previous=old;s.auto=false;s.tabs=true;
                        Commit(s);Progress(Pending?RestartMessage:SelectedMessage);
                    }
                    break;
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
        if(String.IsNullOrEmpty(folder))throw new DirectoryNotFoundException(I18n.T("ショートカットの保存先が見つかりません。","Shortcut folder not found."));
        return folder;
#endif
    }
    // WScript.Shell can reject target names outside the system ANSI code page.
    // Keep the IShellLinkW vtable in shobjidl_core.h order, including unused entries.
    [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellLinkW {
        void GetPath([Out,MarshalAs(UnmanagedType.LPWStr)] StringBuilder value,int length,IntPtr data,uint flags);
        void GetIDList(out IntPtr value);
        void SetIDList(IntPtr value);
        void GetDescription([Out,MarshalAs(UnmanagedType.LPWStr)] StringBuilder value,int length);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string value);
        void GetWorkingDirectory([Out,MarshalAs(UnmanagedType.LPWStr)] StringBuilder value,int length);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string value);
        void GetArguments([Out,MarshalAs(UnmanagedType.LPWStr)] StringBuilder value,int length);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string value);
        void GetHotkey(out ushort key);
        void SetHotkey(ushort key);
        void GetShowCmd(out int value);
        void SetShowCmd(int value);
        void GetIconLocation([Out,MarshalAs(UnmanagedType.LPWStr)] StringBuilder value,int length,out int index);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string path,int index);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string path,uint reserved);
        void Resolve(IntPtr parent,uint flags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string path);
    }
    static void CreateShortcut(bool desktop,bool manage,bool automatic){
        string linkPath=Path.Combine(ShortcutFolder(desktop),manage?"Zed Typst Manager.lnk":"Zed Typst.lnk");
        if(File.Exists(linkPath)){
            if(automatic)return;
            throw new IOException(I18n.T("同名のショートカットが既にあります。","A shortcut with this name already exists."));
        }
        string resource=manage?"manager.ico":"editor.ico";
        string icon=Path.Combine(InstallDir,resource);
        if(!File.Exists(icon)){
            using(var source=typeof(Manager).Assembly.GetManifestResourceStream(resource))
            using(var file=new FileStream(icon,FileMode.CreateNew,FileAccess.Write))source.CopyTo(file);
        }
        var link=(IShellLinkW)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("00021401-0000-0000-C000-000000000046")));
        try{
            link.SetPath(Path.Combine(InstallDir,Feed.Program));
            link.SetArguments(manage?"--manager":"--launch");
            link.SetWorkingDirectory(InstallDir);
            link.SetIconLocation(icon,0);
            link.SetDescription(manage?I18n.T("更新と設定","Updates and settings"):I18n.T("エディタを直接起動","Open the editor"));
            ((System.Runtime.InteropServices.ComTypes.IPersistFile)link).Save(linkPath,true);
        }finally{Marshal.FinalReleaseComObject(link);}
    }
    internal static void Shortcut(){CreateShortcut(true,false,false);}
    static void EnsureShortcuts(){
        // One migration for existing installations. Respect removed shortcuts on later launches.
        var marker=Path.Combine(Root,"shortcuts-v1");
        if(File.Exists(marker))return;
        try{
            using(File.Open(marker,FileMode.CreateNew,FileAccess.Write,FileShare.None)){}
        }catch(IOException){return;}catch(UnauthorizedAccessException){return;}
        foreach(string kind in Integrated?new[]{"manager"}:new[]{"desktop","editor","manager"}){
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
#if SETUP
        bool worker=flag=="--install"||flag=="--install-here"||flag=="--setup-repair";
#else
        bool worker=flag.StartsWith("--")&&Allowed(flag.Substring(2));
#endif
        try{
            Directory.CreateDirectory(Root);
#if SETUP
#if TEST
            if(flag=="--test-restore")return RestoreFromSetup();
#endif
            if(worker){
                if(args.Length>3)throw new ArgumentException("Invalid arguments");
                return Run(flag.Substring(2),args.Length>=2?args[1]:Root,args.Length==3?args[2]:null);
            }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            Application.Run(new SetupForm());
#else
            var s=State();
            if(flag=="--tidy"){
                for(int i=0;i<12;i++){
                    if(Run("tidy")==0&&!retryCleanup)return 0;
                    Thread.Sleep(100);
                }
                return 0;
            }
            if(s.current!=null&&(String.IsNullOrEmpty(s.current.managerVersion)||
               File.Exists(Path.Combine(s.current.PathName(),Feed.Program))||
               (s.previous!=null&&File.Exists(Path.Combine(s.previous.PathName(),Feed.Program)))||
               (Directory.Exists(InstallDir)&&Directory.EnumerateFiles(InstallDir,".manager-*.retired").Any())))
                Run("consolidate");
            if(worker)return Run(flag.Substring(2),null,args.Length==2&&flag=="--integrate"?args[1]:null);
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            if(s.current!=null){
                if(Integrated&&!File.Exists(Record)&&!Busy())Run("protect");
                if(Pending&&!Busy())Run("finish-now");
                EnsureShortcuts();
                UpgradePreviewKeys();
                if(OpenEditor(flag)){
                    Launch(flag=="--sample"?Example:flag=="--launch"?(args.Length>1?args[1]:null):flag);
                    return 0;
                }
            }
            if(s.current==null){
                MessageBox.Show(I18n.T("初回の導入には Zed-Typst-Setup.exe を使用してください。","Run Zed-Typst-Setup.exe to install Zed Typst."),"Zed Typst Manager");
                return 0;
            }
            do{I18n.Restart=false;Application.Run(new MainForm());}while(I18n.Restart);
#endif
            return 0;
        }catch(Exception e){
            string message=e.GetBaseException().Message;
            if(flag=="--tidy")return 1;
            if(worker){
                try{Progress(message,error:true);WriteLog(flag+" "+message);}catch(Exception){}
            }else MessageBox.Show(message,Application.ProductName,MessageBoxButtons.OK,MessageBoxIcon.Warning);
            return 1;
        }finally{
#if !TEST
            // Windows can hold a mapped executable until the process exits.
            // One short retry, with a fallback on the next normal launch.
            if(retryCleanup&&flag!="--tidy"){
                try{
                    var current=State().current;
                    if(current!=null&&Feed.Hash(Controller)==current.manager)
                        Process.Start(new ProcessStartInfo(Controller,"--tidy"){UseShellExecute=false,CreateNoWindow=true});
                }catch(Exception){}
            }
#endif
        }
    }
}
