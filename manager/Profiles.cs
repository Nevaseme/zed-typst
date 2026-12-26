// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using System.Windows.Forms;
using Index=System.Collections.Generic.Dictionary<string,System.Collections.Generic.Dictionary<string,object>>;

internal static partial class Manager {
    static readonly Version ProfileMinimum=new Version(2,6,1,0);
    static readonly string[] ConfigItems={"settings.json","global_settings.json","keymap.json",
        "tasks.json","debug.json","themes","snippets"};
#if TEST
    static string OriginalConfig {get{return Path.Combine(Root+".official","config");}}
    static string OriginalExtensions {get{return Path.Combine(Root+".official",@"extensions\installed");}}
#else
    static string OriginalConfig {get{return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),"Zed");}}
    static string OriginalExtensions {get{return Path.Combine(local,@"Zed\extensions\installed");}}
#endif
    static string ProfilePath(Integration meta){
        if(String.IsNullOrEmpty(meta.profile))return Data;
        if(!Regex.IsMatch(meta.profile,@"\A[a-f0-9]{32}\z"))throw new IOException(Changed);
        return Path.Combine(Root,"profiles",meta.profile);
    }
    static string Baseline(string profile){return Path.Combine(profile,"imported.json");}

    static void PrepareTypst(string profile,string dir,Package p){
        string ext=Path.Combine(profile,@"extensions\installed\typst");
        PlainPath(ext);
        foreach(string key in p.files.Keys.Where(x=>x.StartsWith("runtime/typst/",StringComparison.Ordinal))){
            string target=Path.Combine(ext,key.Substring("runtime/typst/".Length));
            PlainPath(target);
            CopyMissing(Path.Combine(dir,key),target);
        }
        if(profile!=Data)SeedIndex(profile,dir);
    }

    // A missing index can race opening the first .typ file. Seed the bundled
    // language synchronously and reuse only entries for copied extensions.
    static void SeedIndex(string profile,string dir){
        string dest=Path.Combine(profile,@"extensions\index.json");
        if(File.Exists(dest))return;
        var index=Feed.Read<Index>(Path.Combine(dir,"typst-index.inc"));
        var installed=new HashSet<string>(Items(profile).Where(k=>k.StartsWith("ext:",StringComparison.Ordinal)).Select(k=>k.Substring(4)));
        string source=Path.Combine(Path.GetDirectoryName(OriginalExtensions),"index.json");
        if(installed.Count>0&&File.Exists(source)){
            PlainPath(source);
            Index stock=null;
            try{stock=Feed.Read<Index>(source);}
            catch(ArgumentException){}catch(InvalidOperationException){}
            if(stock!=null)foreach(var section in index){
                Dictionary<string,object> items;
                if(!stock.TryGetValue(section.Key,out items)||items==null)continue;
                foreach(var entry in items){
                    var data=entry.Value as Dictionary<string,object>;
                    if(data==null||section.Value.ContainsKey(entry.Key))continue;
                    object owner;
                    string id=section.Key=="extensions"?entry.Key:
                        data.TryGetValue("extension",out owner)?owner as string:null;
                    if(id!=null&&installed.Contains(id))section.Value.Add(entry.Key,data);
                }
            }
        }
        Save(dest,index);
        // Zed compares modification times. A partial index should be rebuilt
        // by Zed, never hide extensions that weren't in the original cache.
        bool complete=installed.All(id=>index["extensions"].ContainsKey(id));
        var modified=Directory.GetLastWriteTimeUtc(Path.GetDirectoryName(ItemPath(profile,"ext:typst")));
        if(!complete||File.GetLastWriteTimeUtc(dest)<=modified)
            File.SetLastWriteTimeUtc(dest,modified.AddSeconds(complete?1:-1));
    }

    // Only known config items and installed extensions participate. Never
    // walk the rest of the data directory (databases, work trees, caches).
    static void PlainPath(string path){
        for(string p=path;p!=null;p=Path.GetDirectoryName(p)){
            try{
                if((File.GetAttributes(p)&FileAttributes.ReparsePoint)!=0)
                    throw new IOException(I18n.T("リンク先の設定は変更できません。","Cannot transfer linked settings. ")+p);
            }catch(FileNotFoundException){}catch(DirectoryNotFoundException){}
        }
    }
    static string ItemPath(string profile,string key){
        bool ext=key.StartsWith("ext:",StringComparison.Ordinal);
        string root=profile==null?(ext?OriginalExtensions:OriginalConfig):
            Path.Combine(profile,ext?@"extensions\installed":"config");
        return Path.Combine(root,ext?key.Substring(4):key);
    }
    static IEnumerable<string> Items(string profile){
        foreach(string name in ConfigItems)yield return name;
        string installed=ItemPath(profile,"ext:");
        PlainPath(installed);
        if(!Directory.Exists(installed))yield break;
        foreach(string path in Directory.EnumerateDirectories(installed)){
            string name=Path.GetFileName(path);
            // Dev extensions are links to source checkouts. The bundled
            // Typst extension belongs only to the replacement editor.
            if(name.Equals("typst",StringComparison.OrdinalIgnoreCase)||
                (File.GetAttributes(path)&FileAttributes.ReparsePoint)!=0)continue;
            yield return "ext:"+name;
        }
    }
    static string Fingerprint(string path){
        PlainPath(path);
        if(File.Exists(path))return Feed.Hash(path);
        if(!Directory.Exists(path))return null;
        var listing=new System.Text.StringBuilder();
        foreach(string child in Directory.EnumerateFileSystemEntries(path).OrderBy(x=>x,StringComparer.Ordinal)){
            listing.Append(Path.GetFileName(child)).Append('\0').Append(Fingerprint(child)).Append('\n');
        }
        using(var hash=SHA256.Create())return "dir:"+BitConverter.ToString(hash.ComputeHash(Utf8.GetBytes(listing.ToString())));
    }
    static void CopyItem(string from,string to){
        PlainPath(from);PlainPath(to);
        Directory.CreateDirectory(Path.GetDirectoryName(to));
        if(File.Exists(from)){File.Copy(from,to);return;}
        Directory.CreateDirectory(to);
        foreach(string child in Directory.EnumerateFileSystemEntries(from))
            CopyItem(child,Path.Combine(to,Path.GetFileName(child)));
    }
    static void ImportProfile(Integration meta){
        string profile=ProfilePath(meta);
        PlainPath(profile);
        if(profile==Data||Directory.Exists(profile))throw new IOException(Changed);
        Directory.CreateDirectory(Path.Combine(profile,"config"));
        var baseline=new Dictionary<string,string>();
        foreach(string key in Items(null)){
            string src=ItemPath(null,key),dst=ItemPath(profile,key);
            string before=Fingerprint(src);
            if(before==null)continue;
            CopyItem(src,dst);
            if(Fingerprint(dst)!=before)throw new IOException(Changed);
            baseline.Add(key,before);
        }
        Save(Baseline(profile),baseline);
    }
    internal static bool CanImportLegacyProfile(Selection state){
        return Integrated&&!Pending&&state.current!=null&&ControllerVersion(state.Active())>=ProfileMinimum&&
            String.IsNullOrEmpty(ReadIntegration().profile)&&(Directory.Exists(OriginalConfig)||Directory.Exists(OriginalExtensions));
    }
    // Earlier replacements used the same data directory as the separate
    // install. Leave it intact. Publish the new profile only after validation.
    static void ImportLegacyProfile(Selection state){
        if(!CanImportLegacyProfile(state))throw new IOException(Changed);
        CheckPaths();
        var meta=ReadIntegration();
        var slot=state.Active();
        if(meta.slot!=slot.directory||Feed.Hash(Backup)!=meta.original||
           Feed.Hash(InstallPath)!=meta.installed||Feed.Hash(EditorFile(slot))!=meta.installed)throw new IOException(Changed);
        if(InUse())throw new IOException(I18n.T("Zed を終了してから再試行してください。","Close Zed and try again."));
        var package=Feed.Verify(slot.PathName(),slot.tag,slot.manager);
        meta.profile=Guid.NewGuid().ToString("N");
        ImportProfile(meta);
        PrepareTypst(ProfilePath(meta),slot.PathName(),package);
        using(File.Open(InstallPath,FileMode.Open,FileAccess.ReadWrite,FileShare.None)){
            var original=ReadIntegration();
            try{RecordIntegration(meta);}
            catch{RecordIntegration(original);throw;}
        }
    }
    static DialogResult ChooseRestore(Integration meta){
        string profile=ProfilePath(meta);
        bool canKeep=profile!=Data&&File.Exists(Baseline(profile))&&
            Directory.Exists(Path.Combine(profile,"config"))&&Directory.Exists(Path.Combine(profile,@"extensions\installed"));
#if TEST
        switch(Environment.GetEnvironmentVariable("ZTM_TEST_RESTORE")){
            case "cancel":return DialogResult.Cancel;
            case "keep":if(!canKeep)throw new IOException(Changed);return DialogResult.Yes;
            default:return DialogResult.No;
        }
#else
        if(!canKeep){
            return MessageBox.Show(I18n.T("公式 Zed を元の設定と拡張機能で復元しますか？","Restore Zed with its original settings and extensions?"),
                "Zed Typst Manager",MessageBoxButtons.OKCancel,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2)==DialogResult.OK?
                DialogResult.No:DialogResult.Cancel;
        }
        return MessageBox.Show(I18n.T(
            "公式 Zed に戻すとき、Zed Typst での設定と拡張機能の変更を引き継ぎますか？\n\nはい　変更を引き継ぐ\nいいえ　置き換え前の設定を使う\nキャンセル　Zed Typst を使い続ける",
            "Keep the settings and extension changes you made in Zed Typst when restoring Zed?\n\nYes — Keep my changes\nNo — Use my original setup\nCancel — Stay on Zed Typst"),
            "Zed Typst Manager",MessageBoxButtons.YesNoCancel,MessageBoxIcon.Question,MessageBoxDefaultButton.Button3);
#endif
    }

    // Stage complete items before moving anything. Only real enumerated
    // names become paths; the baseline is a lookup, never a list of targets.
    sealed class Transfer {
        public string source,target,staged,backup,before,after;
    }
    static void MoveItem(string from,string to){
        PlainPath(from);PlainPath(to);
        Directory.CreateDirectory(Path.GetDirectoryName(to));
        if(File.Exists(from))File.Move(from,to);
        else Directory.Move(from,to);
    }
    static void KeepProfile(Integration meta,Action restore){
        string profile=ProfilePath(meta);
        if(profile==Data)throw new IOException(Changed);
        PlainPath(Baseline(profile));
        var baseline=new Dictionary<string,string>(Feed.Read<Dictionary<string,string>>(Baseline(profile)),StringComparer.OrdinalIgnoreCase);
        string transaction=Path.Combine(Recovery,"settings-"+Guid.NewGuid().ToString("N"));
        var changes=new List<Transfer>();
        foreach(string key in Items(profile).Union(Items(null),StringComparer.OrdinalIgnoreCase)){
            string src=ItemPath(profile,key),dst=ItemPath(null,key),previous;
            baseline.TryGetValue(key,out previous);
            string current=Fingerprint(src);
            if(current==previous)continue;
            string original=Fingerprint(dst);
            if(original==current)continue;
            if(original!=previous)throw new IOException(I18n.T("公式 Zed 側でも変更されています。上書きしません。","Also changed in Zed. No settings were overwritten. ")+dst);
            string name=key.Replace(':','-');
            changes.Add(new Transfer{source=src,target=dst,staged=Path.Combine(transaction,"new",name),
                backup=Path.Combine(transaction,"original",name),before=original,after=current});
        }
        foreach(var item in changes.Where(c=>c.after!=null)){
            CopyItem(item.source,item.staged);
            if(Fingerprint(item.staged)!=item.after)throw new IOException(Changed);
        }
        var undo=new Stack<Action>();
        try{
            foreach(var item in changes){
                if(Fingerprint(item.target)!=item.before)throw new IOException(Changed);
                if(item.before!=null){
                    MoveItem(item.target,item.backup);
                    undo.Push(()=>MoveItem(item.backup,item.target));
                }
                if(item.after!=null){
                    MoveItem(item.staged,item.target);
                    undo.Push(()=>MoveItem(item.target,item.staged));
                }
            }
            restore();
        }catch{
            while(undo.Count>0)undo.Pop()();
            throw;
        }
    }
}
