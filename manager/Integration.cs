// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Windows.Forms;

internal sealed class Integration {
    public string profile {get;set;}
    public string slot {get;set;}
    public string installDir {get;set;}
    public string executable {get;set;}
    public string original {get;set;}
    public string installed {get;set;}
    public string prior {get;set;}
}

internal static partial class Manager {
    internal static string StandardPath {
        get {
#if TEST
            return Path.Combine(Root+".official",@"Programs\Zed\Zed.exe");
#else
            return Path.Combine(local,@"Programs\Zed\Zed.exe");
#endif
        }
    }
    static string selectedEditor,rememberedEditor;
    static string LocalEditor(string file){
        var full=ProgramPath(file);
#if TEST
        if(!full.StartsWith(Path.GetDirectoryName(Root)+"\\",StringComparison.OrdinalIgnoreCase))throw new IOException(Changed);
#endif
        if(!String.Equals(Path.GetFileName(full),"Zed.exe",StringComparison.OrdinalIgnoreCase)
            ||new DriveInfo(Path.GetPathRoot(full)).DriveType!=DriveType.Fixed
            ||full.StartsWith(Root+"\\",StringComparison.OrdinalIgnoreCase)
            ||full.StartsWith(Recovery+"\\",StringComparison.OrdinalIgnoreCase))
            throw new IOException(I18n.T("公式 Zed の Zed.exe を選択してください。","Select the installed Zed.exe on a local drive."));
        return full;
    }
    internal static string InstallPath {
        get{
            if(selectedEditor!=null)return selectedEditor;
            if(Integrated){
                var recorded=ReadIntegration().executable;
                return String.IsNullOrEmpty(recorded)?StandardPath:LocalEditor(recorded);
            }
            return !String.IsNullOrEmpty(rememberedEditor)&&File.Exists(rememberedEditor)?LocalEditor(rememberedEditor):StandardPath;
        }
    }
    internal static string PickEditor(IWin32Window owner){
        using(var dialog=new OpenFileDialog{Title=I18n.T("公式 Zed の本体を選択","Select the installed Zed editor"),
            Filter="Zed (Zed.exe)|Zed.exe",FileName="Zed.exe",CheckFileExists=true,RestoreDirectory=true}){
            if(File.Exists(InstallPath))dialog.InitialDirectory=Path.GetDirectoryName(InstallPath);
            return dialog.ShowDialog(owner)==DialogResult.OK?LocalEditor(dialog.FileName):null;
        }
    }
    // Keep the original and a minimal restore record outside both the
    // application directory and the user profile, even for default installs.
    static string Recovery {get{return Root+"Recovery";}}
    static string Backup {get{return Path.Combine(Recovery,"Zed.original.exe");}}
    static string LegacyBackup {get{return Path.Combine(Root,"Zed.original.exe");}}
    static string Record {get{return Path.Combine(Recovery,"integration.json");}}
    static string Marker {get{return Path.Combine(Root,"integration.json");}}
    static string Queue {get{return Path.Combine(Root,"pending");}}
    internal static bool Integrated {get{return File.Exists(Record)||File.Exists(Marker);}}
    internal static bool Pending {get{return File.Exists(Queue);}}
    internal static string RestartMessage {get{return I18n.T("Zed を終了すると更新を適用します。","Quit Zed to finish updating.");}}
    static string Changed {get{return I18n.T("Zed のファイルが変更されています。上書きを中止しました。","Zed files have changed. No files were replaced.");}}
    static Integration ReadIntegration(){return Feed.Read<Integration>(File.Exists(Record)?Record:Marker);}
    static void RecordIntegration(Integration meta){
        meta.installDir=InstallDir;
        Save(Record,meta);
        Save("integration.json",meta);
    }
    // Runs only under the per-user installation lock. Support the original
    // 2.3 layout as well as a lost working copy of the integration record.
    static void ProtectOriginal(){
        CheckPaths();
        var meta=ReadIntegration();
        if(!File.Exists(Record)){
            Directory.CreateDirectory(Recovery);
            if(!File.Exists(Backup)&&File.Exists(LegacyBackup)){
                if(Feed.Hash(LegacyBackup)!=meta.original)throw new IOException(Changed);
                CopyMissing(LegacyBackup,Backup);
            }
            if(Feed.Hash(Backup)!=meta.original)throw new IOException(Changed);
            RecordIntegration(meta);
            if(File.Exists(LegacyBackup)&&Feed.Hash(LegacyBackup)==meta.original)File.Delete(LegacyBackup);
        }else if(!File.Exists(Marker))Save("integration.json",meta);
    }
    static bool ConfirmIntegration(){
#if TEST
        return true;
#else
        return MessageBox.Show(InstallPath+"\n\n"+I18n.T(
            "Zed を終了してください。公式版をバックアップし、設定と拡張機能をコピーして Zed Typst に置き換えます。公式版に戻すときに、変更を引き継ぐか選べます。続けますか？",
            "Close Zed first. Manager will back up Zed, copy your settings and extensions, and replace the editor. When restoring Zed you can choose whether to keep your changes. Continue?"),
            "Zed Typst Manager",MessageBoxButtons.YesNo,MessageBoxIcon.Warning,MessageBoxDefaultButton.Button2)==DialogResult.Yes;
#endif
    }
    static void CheckPaths(){
        for(var dir=new FileInfo(InstallPath).Directory;dir!=null;dir=dir.Parent){
            if(dir.Exists&&(dir.Attributes&FileAttributes.ReparsePoint)!=0)throw new IOException(Changed);
        }
        foreach(string path in new[]{Root,Path.GetDirectoryName(InstallPath),
            Path.GetDirectoryName(Path.GetDirectoryName(InstallPath)),InstallPath,Recovery,Backup,Record,LegacyBackup,Marker}){
            if((Directory.Exists(path)||File.Exists(path))&&(File.GetAttributes(path)&FileAttributes.ReparsePoint)!=0)
                throw new IOException(Changed);
        }
    }
    static void CheckOfficial(){
#if !TEST
        var info=FileVersionInfo.GetVersionInfo(InstallPath);
        if(info.ProductName!="Zed"||info.CompanyName!="Zed Industries, Inc.")throw new IOException(Changed);
        // Ask Windows to check both Authenticode validity and the publisher.
        const string command="$s=Get-AuthenticodeSignature -LiteralPath $env:ZTM_OFFICIAL_PATH;"+
            "if($s.Status -ne 'Valid' -or $s.SignerCertificate.GetNameInfo('SimpleName',$false) -ne 'Zed Industries Inc'){exit 1};exit 0";
        var ps=Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe");
        var start=new ProcessStartInfo(ps,"-NoLogo -NoProfile -NonInteractive -Command \""+command+"\""){
            UseShellExecute=false,CreateNoWindow=true};
        start.EnvironmentVariables["ZTM_OFFICIAL_PATH"]=InstallPath;
        using(var p=Process.Start(start)){
            if(!p.WaitForExit(45000)||p.ExitCode!=0)
                throw new IOException(I18n.T("公式 Zed の署名を確認できません。","Cannot verify the official Zed signature."));
        }
#endif
    }
    static Version IntegrationMinimum {get{return !String.Equals(InstallPath,StandardPath,StringComparison.OrdinalIgnoreCase)?new Version(2,5,6,0):InstallDir==Root?new Version(2,3,0,0):new Version(2,4,0,0);}}
    static string SeparateOnly {get{return I18n.T("この版は別インストール専用です。公式 Zed に戻してから選択してください。","This version requires a separate install. Restore official Zed before selecting it.");}}
    static string EditorFile(Slot slot){
        var dir=slot.PathName();
        if(ControllerVersion(slot)<IntegrationMinimum)
            throw new IOException(SeparateOnly);
        if(Feed.Hash(Path.Combine(dir,"package.json"))!=slot.index)throw new IOException(Changed);
        string file=Path.Combine(dir,Feed.Editor);
        if(Feed.Hash(file)!=Feed.Read<Package>(Path.Combine(dir,"package.json")).files["app/Zed.exe"])throw new IOException(Changed);
        return file;
    }
    static Version AssemblyNameForSlot(string dir){
        return System.Reflection.AssemblyName.GetAssemblyName(Path.Combine(dir,Feed.Program)).Version;
    }
    static bool InUse(){
        try{using(File.Open(InstallPath,FileMode.Open,FileAccess.ReadWrite,FileShare.None))return false;}
        catch(IOException){return true;}
        catch(UnauthorizedAccessException){return true;}
    }
    // Check the destination before downloading. Swap checks again just before replacing.
    static void CheckAvailable(){
        if(!File.Exists(InstallPath))throw new FileNotFoundException(InstallPath);
        CheckPaths();
        CheckOfficial();
        if(InUse())throw new IOException(I18n.T("Zed を終了し、選択した場所に書き込めることを確認してください。",
            "Close Zed and check that you can write to the selected location."));
    }
    static void Swap(string source,string expected,string next){
        CheckPaths();
        string tmp=InstallPath+"."+Guid.NewGuid().ToString("N")+".new";
        try{
            File.Copy(source,tmp);
            if(Feed.Hash(tmp)!=next||Feed.Hash(InstallPath)!=expected)throw new IOException(Changed);
            if(InUse())throw new IOException(I18n.T("Zed を終了してから再試行してください。","Close Zed and try again."));
            File.Replace(tmp,InstallPath,null);
            if(Feed.Hash(InstallPath)!=next)throw new IOException(Changed);
        }finally{if(File.Exists(tmp))File.Delete(tmp);}
    }
    static void InstallInPlace(Selection s){
        selectedEditor=InstallPath;
        CheckPaths();
        string file=EditorFile(s.Active());
        if(!File.Exists(InstallPath))throw new FileNotFoundException(InstallPath);
        if(InstallPath.StartsWith(InstallDir+"\\",StringComparison.OrdinalIgnoreCase))throw new IOException(Changed);
        string original=Feed.Hash(InstallPath);
        CheckOfficial();
        if(InUse())throw new IOException(I18n.T("Zed を終了してから再試行してください。","Close Zed and try again."));
        var meta=new Integration{executable=InstallPath,slot=s.Active().directory,original=original,installed=Feed.Hash(file)};
        if(ControllerVersion(s.Active())<ProfileMinimum)throw new IOException(SeparateOnly);
        meta.profile=Guid.NewGuid().ToString("N");
        ImportProfile(meta);
        PrepareTypst(ProfilePath(meta),s.Active().PathName(),Feed.Read<Package>(Path.Combine(s.Active().PathName(),"package.json")));
        Directory.CreateDirectory(Recovery);
        CopyMissing(InstallPath,Backup);
        if(Feed.Hash(Backup)!=original)throw new IOException(Changed);
        RecordIntegration(meta);
        try{
            Swap(file,original,meta.installed);
            s.officialPath=InstallPath;s.tabs=true;Save("state.json",s);
        }catch{
            if(File.Exists(InstallPath)&&Feed.Hash(InstallPath)==original){
                File.Delete(Marker);File.Delete(Record);
                if(Feed.Hash(Backup)==original)File.Delete(Backup);
            }
            throw;
        }
    }
    static bool RestoreOfficial(){
        selectedEditor=InstallPath;
        CheckPaths();
        var meta=ReadIntegration();
        string now=Feed.Hash(InstallPath);
        if(Feed.Hash(Backup)!=meta.original)throw new IOException(Changed);
        if(now!=meta.original&&now!=meta.installed&&now!=meta.prior)throw new IOException(Changed);
        var choice=ChooseRestore(meta);
        if(choice==DialogResult.Cancel)return false;
        if(InUse())throw new IOException(I18n.T("Zed を終了してから再試行してください。","Close Zed and try again."));
        Action restore=()=>{if(now!=meta.original)Swap(Backup,now,meta.original);};
        if(choice==DialogResult.Yes)KeepProfile(meta,restore);
        else restore();
        if(Feed.Hash(InstallPath)!=meta.original)throw new IOException(Changed);
        File.Delete(Queue);
        File.Delete(Marker);
        File.Delete(Record);
        File.Delete(Backup);
        return true;
    }
    // The running editor owns its old slot until it exits. Keep the new
    // selection durable and retry at shutdown or on the next Manager launch.
    static void Commit(Selection s){
        if(Integrated){
            CheckPaths();
            var meta=ReadIntegration();
            if(Feed.Hash(Backup)!=meta.original||Feed.Hash(InstallPath)!=meta.installed)throw new IOException(Changed);
            EditorFile(s.Active());
            File.WriteAllText(Queue,"");
        }
        CommitManager(s);
        if(Integrated)Finish(s,false);
    }
    static bool Finish(Selection s,bool wait){
        if(!Integrated||!Pending)return true;
        CheckPaths();
        var meta=ReadIntegration();
        string now=Feed.Hash(InstallPath);
        if(Feed.Hash(Backup)!=meta.original||(now!=meta.installed&&now!=meta.prior))throw new IOException(Changed);
        if(s.Active().directory!=meta.slot||now!=meta.installed){
            for(int attempt=0;InUse();attempt++){
                if(!wait||attempt>=60)return false;
                Thread.Sleep(200);
            }
            ValidateSlot(s.Active());
            string file=EditorFile(s.Active());
            var next=new Integration{profile=meta.profile,executable=InstallPath,slot=s.Active().directory,original=meta.original,installed=Feed.Hash(file),prior=now};
            RecordIntegration(next);
            try{if(next.installed!=now)Swap(file,now,next.installed);}
            catch{
                if(Feed.Hash(InstallPath)==now)RecordIntegration(meta);
                throw;
            }
        }
        File.Delete(Queue);
        return true;
    }
}
