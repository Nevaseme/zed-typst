// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

internal sealed class MainForm:ManagerWindow {
    readonly Label title,detail,status;
    readonly Button primary,update,menu,settings,sample;
    readonly AutoSwitch follow;
    readonly ProgressBar bar;
    readonly ContextMenuStrip options,features;
    readonly ToolStripMenuItem change,previous,repair,integrate,versions,importProfile;
    readonly Timer timer=new Timer{Interval=600};
    readonly Icon editor;
    bool setting,waiting,official;
    string last;
    Process job;

    Label LabelAt(int x,int y,int w,int h,Font font,Color color,Color bg){
        return Place(new Label{ForeColor=color,BackColor=bg,TextAlign=ContentAlignment.MiddleLeft,
            Font=font,UseMnemonic=false,AutoEllipsis=true},x,y,w,h);
    }
    Button ButtonAt(string text,int x,int y,int w,Action action,Kind style=Kind.Normal,string glyph=null){
        var b=Place(new Command(this,text,style,glyph),x,y,w,36);
        b.Click+=(o,e)=>Safe(action);
        return b;
    }
    protected override void OnPaint(PaintEventArgs e){
        base.OnPaint(e);
        var g=e.Graphics;
        if(!official)g.DrawIcon(editor,Box(24,22,46,46));
        else Draw(g,"\uE78B",Symbols,Box(24,22,46,46),Muted,TextFormatFlags.HorizontalCenter);
        Round(g,Box(24,90,496,192),8,Surface,Line);
        using(var pen=new Pen(Line)){
            foreach(int y in new[]{160,212})g.DrawLine(pen,Px(40),Px(y),Px(504),Px(y));
        }
        Draw(g,"\uE895",Symbols,Box(37,111,28,28),Muted,TextFormatFlags.HorizontalCenter);
        Draw(g,"\uE8FF",Symbols,Box(37,233,28,28),Muted,TextFormatFlags.HorizontalCenter);
    }
    void Safe(Action action){
        try{action();}catch(Exception ex){MessageBox.Show(this,ex.Message,Text,MessageBoxButtons.OK,MessageBoxIcon.Warning);}
    }
    void Start(string cmd,string path=null){job=Manager.StartWorker(cmd,path);last="";RefreshState();}
    void Launch(string doc){Manager.Launch(doc);Close();}
    static void Open(string value){Process.Start(new ProcessStartInfo(value){UseShellExecute=true});}
    bool Confirm(string text){return MessageBox.Show(this,text,Text,MessageBoxButtons.OKCancel,MessageBoxIcon.Information,MessageBoxDefaultButton.Button2)==DialogResult.OK;}
    ToolStripMenuItem Item(string label,Action click){
        var item=new ToolStripMenuItem(label);
        item.Click+=(o,e)=>Safe(click);options.Items.Add(item);return item;
    }
    internal MainForm(){
        StartPosition=FormStartPosition.CenterScreen;
        FormBorderStyle=FormBorderStyle.FixedSingle;
        ClientSize=Box(0,0,544,352).Size;
        Text="Zed Typst Manager "+Manager.AppVersion;
        using(var stream=typeof(Manager).Assembly.GetManifestResourceStream("editor.ico"))
            editor=new Icon(stream,Px(48),Px(48));
        title=LabelAt(82,17,256,30,Heading,Ink,BackColor);
        detail=LabelAt(83,48,255,21,Small,Muted,BackColor);
        primary=ButtonAt("",348,27,172,()=>Launch(null),Kind.Primary,"\uE8A7");
        LabelAt(75,101,245,22,Font,Ink,Surface).Text=I18n.T("更新","Updates");
        status=LabelAt(75,123,248,32,Small,Muted,Surface);
        status.TextAlign=ContentAlignment.TopLeft;
        bar=Place(new ProgressBar{Visible=false,MarqueeAnimationSpeed=35},78,150,237,4);
        update=ButtonAt(I18n.T("更新を確認","Check for updates"),330,107,172,()=>Start("update"));
        follow=Place(new AutoSwitch(this),25,161,494,50);
        follow.CheckedChanged+=(o,e)=>{
            if(!setting)Safe(()=>{try{Start(follow.Checked?"resume":"pause");}catch{last=null;RefreshState();throw;}});
        };
        LabelAt(75,225,225,22,Font,Ink,Surface).Text=I18n.T("プレビュー","Preview");
        LabelAt(75,247,235,20,Small,Muted,Surface).Text="F8    /    Ctrl+K → V";
        settings=ButtonAt(I18n.T("プレビュー設定","Preview settings"),330,229,172,ShowFeatures,Kind.Normal,"\uE70D");
        ButtonAt(I18n.T("使い方","Help"),13,296,86,()=>Open(Feed.Page+(I18n.English?"#readme":"/blob/main/README.ja.md")),Kind.Quiet,"\uE897");
        sample=ButtonAt(I18n.T("サンプル","Sample"),101,296,100,()=>Launch(Manager.Example),Kind.Quiet,"\uE8A5");
        ButtonAt(I18n.T("保存先","Folder"),203,296,95,()=>Open(Manager.InstallDir),Kind.Quiet,"\uE8B7");
        ButtonAt(I18n.T("ログ","Log"),300,296,74,()=>{
            string path=Path.Combine(Manager.Root,"manager.log");Open(File.Exists(path)?path:Manager.Root);
        },Kind.Quiet,"\uE70B");
        options=new ContextMenuStrip{ShowImageMargin=false,Font=Font};
        features=new ContextMenuStrip{ShowImageMargin=false,ShowCheckMargin=true,Font=Font};
        Option("edit-pdf","Edit PDF");Option("draft","Draft");Option("low-ram","Low RAM");
        Item(I18n.English?"日本語":"English",SwitchLanguage);
        options.Items.Add(new ToolStripSeparator());
        Item(I18n.T("エディタのショートカットを作成","Create desktop shortcut"),()=>{
            Manager.Shortcut();status.Text=I18n.T("デスクトップに「Zed Typst」を作成しました。","Created Zed Typst on the desktop.");
        });
        options.Items.Add(new ToolStripSeparator());
        integrate=Item(I18n.T("既存の Zed に導入…","Install in existing Zed…"),()=>{var path=Manager.PickEditor(this);if(path!=null)Start("integrate",path);});
        importProfile=Item(I18n.T("公式 Zed の設定を取り込む…","Import settings from Zed…"),()=>{
            if(Confirm(I18n.T("Zed を終了してください。公式版の設定と拡張機能をコピーし、次回からそちらを使います。現在の設定は別に残ります。取り込みますか？",
                "Close Zed first. Use a copy of your original Zed settings and extensions starting next launch? Your current settings will be kept separately.")))Start("import-profile");
        });
        change=Item(I18n.T("公式 Zed に切り替え","Switch to official Zed"),()=>{
            Start(Manager.State().tabs?"official":"tabs");
        });
        versions=Item(I18n.T("バージョンを選択…","Choose version…"),SelectVersion);
        previous=Item(I18n.T("前の版に戻す","Previous version"),()=>{
            if(Confirm(I18n.T("前の版に戻し、自動更新を一時停止しますか？","Switch to the previous version and pause automatic updates?")))Start("rollback");
        });
        repair=Item(I18n.T("再インストール","Reinstall"),()=>{
            if(Confirm(I18n.T("設定と原稿を残して再インストールしますか？","Reinstall and keep settings and documents?")))Start("repair");
        });
        options.Items.Add(new ToolStripSeparator());
        Item(I18n.T("配布元を開く","View release"),()=>Open(Feed.Page+"/releases/latest"));
        menu=ButtonAt(I18n.T("その他","More"),416,296,104,()=>options.Show(menu,new Point(menu.Width,menu.Height),ToolStripDropDownDirection.BelowLeft),Kind.Normal,"\uE70D");
        AcceptButton=primary;
        AllowDrop=true;
        DragEnter+=(o,e)=>{if(e.Data.GetDataPresent(DataFormats.FileDrop))e.Effect=DragDropEffects.Copy;};
        DragDrop+=(o,e)=>Safe(()=>{
            var files=(string[])e.Data.GetData(DataFormats.FileDrop);
            if(files.Length!=1||Manager.State().current==null)throw new Exception(I18n.T("インストール後、ファイルかフォルダーを1つドロップしてください。","After installation, drop a single file or folder here."));
            Launch(files[0]);
        });
        Shown+=(o,e)=>Safe(()=>{
            RefreshState();Manager.Auto();timer.Start();
        });
        var nextCheck=DateTime.UtcNow.AddHours(6).AddSeconds(15);
        timer.Tick+=(o,e)=>{
            try{
                if(DateTime.UtcNow>=nextCheck){
                    Manager.Auto();
                    nextCheck=DateTime.UtcNow.AddHours(6).AddSeconds(15);
                }
                RefreshState();
            }catch(IOException){}catch(Exception ex){status.Text=ex.Message;timer.Stop();}
        };
        FormClosed+=(o,e)=>{timer.Dispose();options.Dispose();features.Dispose();editor.Dispose();};
#if TEST
        Shown+=(o,e)=>{
            if(Environment.GetEnvironmentVariable("ZTM_CAPTURE")=="1")BeginInvoke(new Action(()=>{
                CheckRestore();
                using(var img=new Bitmap(Width,Height)){
                    DrawToBitmap(img,new Rectangle(0,0,Width,Height));
                    img.Save(Path.Combine(Manager.Root,"ui.png"));
                }
                Close();
            }));
        };
#endif
    }
#if TEST
    void CheckRestore(){
        timer.Stop();
        try{
            Size before=ClientSize;
            if(Manager.OpenEditor("")||!Manager.OpenEditor("--launch")||
                Manager.OpenEditor("--manager")||!Manager.OpenEditor("--sample"))
                throw new Exception("Wrong double-click or Manager launch behavior");
            if(!menu.Visible||primary.Right>before.Width||!Text.Contains("Manager "+Manager.AppVersion))
                throw new Exception("Install layout or Manager version");
            string file=Path.Combine(Manager.Root,"features","edit-pdf.off");
            ToolStripMenuItem renderer=null;
            foreach(ToolStripMenuItem item in features.Items)
                if((string)item.Tag==file)renderer=item;
            if(renderer==null)throw new Exception("Missing Edit PDF preference");
            bool initial=!File.Exists(file);
            renderer.Checked=initial;
            renderer.PerformClick();
            if(renderer.Checked==initial||File.Exists(file)!=initial)
                throw new Exception("Edit PDF preference was not saved");
            renderer.PerformClick();
            if(renderer.Checked!=initial||File.Exists(file)==initial)
                throw new Exception("Edit PDF preference was not restored");
            WindowState=FormWindowState.Minimized;
            Size minimized=ClientSize;
            RefreshState();
            WindowState=FormWindowState.Normal;
            RefreshState();
            File.WriteAllText(Path.Combine(Manager.Root,"layout.txt"),
                String.Format("before={0} minimized={1} restored={2} buttonRight={3} menuBottom={4}",
                    before,minimized,ClientSize,primary.Right,menu.Bottom));
            if(!menu.Visible||!primary.Visible||!update.Visible||ClientSize.Width!=before.Width)
                throw new Exception("Installed layout after restore");
            if(Manager.State().tabs&&(!detail.Text.Contains(I18n.T("Zed 本体 ","Zed ")+Manager.State().Active().Version())||
               primary.Text!=I18n.T("Zed Typst を起動","Open Zed Typst")||title.Text!="Zed Typst"))
                throw new Exception("Missing editor identity");
            string managerOnly=Manager.UpdateMessage("1.0.0","1.0.0","99.1.0");
            if(managerOnly.Contains("1.0.0")||!managerOnly.Contains("Manager")||!managerOnly.Contains("99.1.0"))
                throw new Exception("Ambiguous Manager update");
            if(!Manager.UpdateMessage("1.0.0","1.1.0",Manager.AppVersion).Contains(I18n.T("Zed 本体 1.1.0","Zed 1.1.0")))
                throw new Exception("Ambiguous editor update");
            using(var icon=typeof(Manager).Assembly.GetManifestResourceStream("editor.ico"))
                if(icon==null||icon.Length<100)throw new Exception("Missing editor shortcut icon");
            foreach(Control c in Controls)
                if(c.Visible&&!ClientRectangle.Contains(c.Bounds))throw new Exception("Clipped control: "+c.Text);
            File.WriteAllText(Path.Combine(Manager.Root,"layout.ok"),"pass");
        }catch(Exception ex){File.WriteAllText(Path.Combine(Manager.Root,"layout-error.txt"),ex.Message);}
        if(Environment.GetEnvironmentVariable("ZTM_CAPTURE")!="1")Close();
    }
#endif
    void SwitchLanguage(){
        I18n.Switch();Close();
    }
    void ShowFeatures(){
        foreach(ToolStripMenuItem item in features.Items)
            item.Checked=!File.Exists((string)item.Tag);
        features.Show(settings,new Point(settings.Width,settings.Height),ToolStripDropDownDirection.BelowLeft);
    }
    void Option(string key,string title){
        var item=new ToolStripMenuItem(title);
        string file=Path.Combine(Manager.Root,"features",key+".off");
        item.Tag=file;
        item.Click+=(o,e)=>Safe(()=>{
            Directory.CreateDirectory(Path.GetDirectoryName(file));
            if(item.Checked)File.WriteAllText(file,"");else File.Delete(file);
            item.Checked=!File.Exists(file);
        });
        features.Items.Add(item);
    }
    void SelectVersion(){
        using(var dialog=new Versions(Manager.State().Active().tag)){
            if(dialog.ShowDialog(this)!=DialogResult.OK)return;
            if(Confirm(dialog.Selected+"\n\n"+I18n.T("選択した版に切り替え、自動更新を一時停止しますか？","Use this release and pause automatic updates?")))
                Start("select-"+dialog.Selected);
        }
    }
    void RefreshState(){
        // A minimized window has a zero client area. Leave its restore bounds
        // and pending worker result untouched until the next visible tick.
        if(WindowState==FormWindowState.Minimized)return;
        bool done=job!=null&&job.HasExited;
        bool busy=(job!=null&&!done)||Manager.Busy();
        var s=Manager.State();
        if(s.current==null){Close();return;}
        var key=String.Join("|",s.Active().directory,busy,s.tabs,s.auto,Manager.Integrated,Manager.Pending);
        bool changed=last!=key;
        if(changed||done){
            last=key;
            official=!s.tabs;
            title.Text=s.tabs?"Zed Typst":I18n.T("公式 Zed","Official Zed");
            Invalidate();
            string mode=Manager.Integrated?I18n.T("既存の Zed を置換済み","Replaces existing Zed"):
                I18n.T("別インストール","Separate install");
            detail.Text=s.tabs?I18n.T("Zed 本体 ","Zed ")+s.Active().Version()+"  ·  "+mode:
                I18n.T("Zed Typst を休止中","Zed Typst is paused");
            primary.Text=s.tabs?I18n.T("Zed Typst を起動","Open Zed Typst"):I18n.T("公式 Zed を起動","Open official Zed");
            primary.Enabled=!busy;
            integrate.Visible=!Manager.Integrated;
            importProfile.Visible=!busy&&Manager.CanImportLegacyProfile(s);
            integrate.Enabled=versions.Enabled=!busy;
            settings.Enabled=features.Enabled=s.tabs&&!busy;
            menu.Enabled=!busy;
            setting=true;follow.Checked=s.tabs&&s.auto;setting=false;
            follow.Enabled=update.Enabled=repair.Enabled=s.tabs&&!busy;
            sample.Visible=s.tabs;
            change.Text=Manager.Integrated?I18n.T("公式 Zed に戻す","Restore official Zed"):s.tabs?I18n.T("公式 Zed に切り替え","Switch to official Zed"):I18n.T("Zed Typst に切り替え","Switch to Zed Typst");
            change.Enabled=!busy&&(!s.tabs||Manager.Official!=null);
            versions.Enabled=!busy&&!Manager.Pending;
            previous.Enabled=!busy&&s.previous!=null;
        }
        if(changed||waiting||busy||done){
            var n=Manager.Status();
            // Don't repeat a previous session's update message on every launch.
            string checkedPath=Path.Combine(Manager.Root,"checked");
            string idle=!s.tabs?I18n.T("Zed Typst の更新を休止中","Zed Typst updates paused"):
                File.Exists(checkedPath)?I18n.T("前回の確認  ","Last check  ")+File.GetLastWriteTime(checkedPath).ToString("yyyy-MM-dd  HH:mm"):
                I18n.T("まだ確認していません","Not checked yet");
            status.ForeColor=!busy&&n!=null&&n.error&&!Manager.Pending?Error:Muted;
            if(!busy&&Manager.Pending)status.Text=Manager.RestartMessage;
            else if(busy)status.Text=n!=null&&n.percent<100?n.text:I18n.T("確認中…","Checking…");
            else if(n!=null&&(waiting||done||n.error))status.Text=n.text;
            else status.Text=idle;
            bar.Visible=busy;
            status.TextAlign=ContentAlignment.TopLeft;
            if(busy){
                bool known=n!=null&&n.percent>=4&&n.percent<100;
                bar.Style=known?ProgressBarStyle.Continuous:ProgressBarStyle.Marquee;
                if(known)bar.Value=n.percent;
            }
        }
        waiting=busy;
        if(done){job.Dispose();job=null;}
    }
}
