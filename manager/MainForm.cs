// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

internal sealed class MainForm:Form {
    static readonly Color Ink=Color.FromArgb(27,39,43),Gray=Color.FromArgb(77,91,96),
        Accent=Color.FromArgb(10,99,87),Line=Color.FromArgb(211,219,222);
    readonly Label title,detail,status;
    readonly Button primary,update,menu;
    readonly CheckBox follow,here;
    readonly ProgressBar bar;
    readonly ContextMenuStrip options;
    readonly ToolStripMenuItem change,previous,repair,integrate,versions,features;
    readonly LinkLabel language;
    readonly LinkLabel sample,folder,log;
    readonly Timer timer=new Timer{Interval=600};
    bool setting,waiting;
    string last;
    Process job;
    float scale=1;

    Label LabelAt(int x,int y,int w,int h,float size,Color color,bool bold=false){
        var l=new Label{Bounds=new Rectangle(x,y,w,h),ForeColor=color,TextAlign=ContentAlignment.MiddleLeft,
            Font=new Font("Yu Gothic UI",size,bold?FontStyle.Bold:FontStyle.Regular),UseMnemonic=false,AutoEllipsis=true};
        Controls.Add(l);return l;
    }
    Button ButtonAt(string text,int x,int y,int w,int h,Action action,bool strong=false){
        var b=new Button{Text=text,Bounds=new Rectangle(x,y,w,h),FlatStyle=FlatStyle.Flat,Cursor=Cursors.Hand,
            ForeColor=strong?Color.White:Ink,BackColor=strong?Accent:Color.White,
            Font=new Font("Yu Gothic UI",10.5f,strong?FontStyle.Bold:FontStyle.Regular)};
        b.FlatAppearance.BorderColor=strong?Accent:Line;
        b.FlatAppearance.MouseOverBackColor=strong?Color.FromArgb(6,79,70):Color.FromArgb(236,245,244);
        b.EnabledChanged+=(o,e)=>{
            b.BackColor=b.Enabled?(strong?Accent:Color.White):Color.FromArgb(244,246,247);
            b.FlatAppearance.BorderColor=b.Enabled&&strong?Accent:Line;
        };
        b.Click+=(o,e)=>Safe(action);Controls.Add(b);return b;
    }
    LinkLabel Link(string text,int x,int y,Action click){
        var l=new LinkLabel{Text=text,AutoSize=true,Location=new Point(x,y),LinkColor=Accent,ActiveLinkColor=Ink,
            LinkBehavior=LinkBehavior.HoverUnderline,Font=new Font("Yu Gothic UI",10)};
        l.LinkClicked+=(o,e)=>Safe(click);Controls.Add(l);return l;
    }
    void Safe(Action action){
        try{action();}catch(Exception ex){MessageBox.Show(this,ex.Message,Text,MessageBoxButtons.OK,MessageBoxIcon.Warning);}
    }
    void Start(string cmd){job=Manager.StartWorker(cmd);last="";RefreshState();}
    void Launch(string doc){Manager.Launch(doc);Close();}
    static void Open(string value){Process.Start(new ProcessStartInfo(value){UseShellExecute=true});}
    bool Confirm(string text){return MessageBox.Show(this,text,Text,MessageBoxButtons.OKCancel,MessageBoxIcon.Information)==DialogResult.OK;}
    ToolStripMenuItem Item(string label,Action click){
        var item=new ToolStripMenuItem(label);
        item.Click+=(o,e)=>Safe(click);options.Items.Add(item);return item;
    }
    internal MainForm(){
        AutoScaleDimensions=new SizeF(96,96);AutoScaleMode=AutoScaleMode.Dpi;
        StartPosition=FormStartPosition.CenterScreen;MaximizeBox=false;FormBorderStyle=FormBorderStyle.FixedSingle;
        Font=new Font("Yu Gothic UI",10);ClientSize=new Size(480,221);BackColor=Color.White;
        Text="Zed Typst Manager "+Manager.AppVersion;
        Icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        title=LabelAt(19,14,264,31,12,Ink,true);
        detail=LabelAt(20,44,263,25,10,Gray);
        here=new CheckBox{Text=I18n.T("既存の Zed に導入する","Install in existing Zed"),Bounds=new Rectangle(22,72,435,28),ForeColor=Ink};
        Controls.Add(here);
        primary=ButtonAt(I18n.T("インストール","Install"),294,22,165,40,()=>{
            if(Manager.State().current==null)Start(here.Checked?"install-here":"install");else Launch(null);
        },true);
        follow=new CheckBox{Text=I18n.T("自動更新（6時間ごと）","Auto-update every 6 hours"),Bounds=new Rectangle(22,82,245,32),ForeColor=Ink};
        follow.CheckedChanged+=(o,e)=>{if(!setting)Safe(()=>Start(follow.Checked?"resume":"pause"));};
        Controls.Add(follow);
        update=ButtonAt(I18n.T("更新を確認","Check for updates"),294,80,165,34,()=>Start("update"));
        status=LabelAt(20,119,439,43,9.8f,Gray);
        bar=new ProgressBar{Bounds=new Rectangle(22,163,437,6),Visible=false,MarqueeAnimationSpeed=26};
        Controls.Add(bar);
        Link(I18n.T("使い方","Help"),20,188,()=>Open(Feed.Page+(I18n.English?"#readme":"/blob/main/README.ja.md")));
        language=Link(I18n.English?"日本語":"English",210,188,SwitchLanguage);
        sample=Link(I18n.T("サンプルを開く","Sample"),97,188,()=>Launch(Manager.Example));
        folder=Link(I18n.T("保存先","Folder"),217,188,()=>Open(Manager.Root));
        log=Link(I18n.T("ログ","Log"),284,188,()=>{string p=Path.Combine(Manager.Root,"manager.log");Open(File.Exists(p)?p:Manager.Root);});
        options=new ContextMenuStrip{ShowImageMargin=false,Font=Font};
        features=new ToolStripMenuItem(I18n.T("試験機能","Preview features"));
        options.Items.Add(features);
        Option("edit-pdf","Edit PDF");Option("draft","Draft");Option("low-ram","Low RAM");
        Item(I18n.English?"日本語":"English",SwitchLanguage);
        options.Items.Add(new ToolStripSeparator());
        Item(I18n.T("エディタのショートカットを作成","Create desktop shortcut"),()=>{
            Manager.Shortcut();status.Text=I18n.T("デスクトップに「Zed Typst」を作成しました。","Created Zed Typst on the desktop.");
        });
        options.Items.Add(new ToolStripSeparator());
        integrate=Item(I18n.T("既存の Zed に導入…","Install in existing Zed…"),()=>Start("integrate"));
        change=Item(I18n.T("公式 Zed に切り替え","Switch to official Zed"),()=>{
            if(Manager.Integrated&&!Confirm(I18n.T("Zed を終了してください。バックアップから公式 Zed を復元しますか？","Close Zed first. Restore the original executable from backup?")))return;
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
        menu=ButtonAt(I18n.T("その他  ▾","More  ▾"),364,180,95,34,ShowOptions);
        AllowDrop=true;
        DragEnter+=(o,e)=>{if(e.Data.GetDataPresent(DataFormats.FileDrop))e.Effect=DragDropEffects.Copy;};
        DragDrop+=(o,e)=>Safe(()=>{
            var files=(string[])e.Data.GetData(DataFormats.FileDrop);
            if(files.Length!=1||Manager.State().current==null)throw new Exception(I18n.T("インストール後、ファイルかフォルダーを1つドロップしてください。","After installation, drop a single file or folder here."));
            Launch(files[0]);
        });
        Shown+=(o,e)=>Safe(()=>{
            scale=CurrentAutoScaleDimensions.Width/96f;
            MinimumSize=SizeFromClientSize(new Size((int)(480*scale),(int)(167*scale)));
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
        FormClosed+=(o,e)=>{timer.Dispose();options.Dispose();};
#if TEST
        Shown+=(o,e)=>{
            string installed=Environment.GetEnvironmentVariable("ZTM_LAYOUT_STATE");
            if(!String.IsNullOrEmpty(installed))BeginInvoke(new Action(()=>CheckRestore(installed)));
            if(Environment.GetEnvironmentVariable("ZTM_CAPTURE")=="1")BeginInvoke(new Action(()=>{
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
    // In an empty test profile, simulate the install worker finishing while minimized.
    void CheckRestore(string installed){
        timer.Stop();
        try{
            Size before=ClientSize;
            if(Manager.OpenEditor("")||!Manager.OpenEditor("--launch")||
                Manager.OpenEditor("--manager")||!Manager.OpenEditor("--sample"))
                throw new Exception("Wrong double-click or Manager launch behavior");
            if(!I18n.English||primary.Text!="Install")throw new Exception("First launch must use English");
            if(menu.Visible||primary.Right>before.Width||!Text.Contains("Manager "+Manager.AppVersion))
                throw new Exception("Install layout or Manager version");
            WindowState=FormWindowState.Minimized;
            Size minimized=ClientSize;
            File.Copy(installed,Path.Combine(Manager.Root,"state.json"));
            RefreshState();
            WindowState=FormWindowState.Normal;
            RefreshState();
            File.WriteAllText(Path.Combine(Manager.Root,"layout.txt"),
                String.Format("before={0} minimized={1} restored={2} buttonRight={3} menuBottom={4}",
                    before,minimized,ClientSize,primary.Right,menu.Bottom));
            if(!menu.Visible||!primary.Visible||!update.Visible||ClientSize.Width!=before.Width)
                throw new Exception("Installed layout after restore");
            if(!detail.Text.Contains(I18n.T("Zed 本体 ","Zed ")+Manager.State().current.Version())||
               primary.Text!=I18n.T("Zed Typst を起動","Open Zed Typst")||!title.Text.Contains(I18n.T("管理","Manage")))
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
    void ShowOptions(){
        foreach(ToolStripMenuItem item in features.DropDownItems)
            item.Checked=!File.Exists((string)item.Tag);
        options.Show(menu,new Point(0,menu.Height));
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
        features.DropDownItems.Add(item);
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
        bool ready=s.current!=null;
        var key=String.Join("|",ready?s.Active().directory:"",busy,s.tabs,s.auto,Manager.Integrated,Manager.Pending);
        bool changed=last!=key;
        if(changed||done){
            last=key;
            title.Text=ready?I18n.T("エディタの管理","Manage editor"):I18n.T("Zed Typst のインストール","Install Zed Typst");
            detail.Text=!ready?@"%LOCALAPPDATA%\ZedTypst":s.tabs?I18n.T("Zed 本体 ","Zed ")+s.Active().Version()+"  ·  r"+s.Active().Revision():I18n.T("起動先　公式 Zed","Launches official Zed");
            primary.Text=!ready?(busy?I18n.T("処理中…","Working…"):I18n.T("インストール","Install")):s.tabs?I18n.T("Zed Typst を起動","Open Zed Typst"):I18n.T("公式 Zed を起動","Open official Zed");
            primary.Enabled=!busy;
            here.Visible=!ready&&File.Exists(Manager.InstallPath);
            here.Enabled=!busy;
            int extra=here.Visible?34:0;
            language.Visible=!ready;language.Enabled=!busy;
            integrate.Visible=File.Exists(Manager.InstallPath)&&!Manager.Integrated;
            integrate.Enabled=versions.Enabled=!busy;
            features.Enabled=s.tabs&&!busy;
            menu.Enabled=!busy;
            setting=true;follow.Checked=s.auto;setting=false;
            follow.Enabled=update.Enabled=repair.Enabled=s.tabs&&!busy;
            update.Visible=follow.Visible=menu.Visible=folder.Visible=ready;
            sample.Visible=ready&&s.tabs;
            change.Text=Manager.Integrated?I18n.T("公式 Zed に戻す","Restore official Zed"):s.tabs?I18n.T("公式 Zed に切り替え","Switch to official Zed"):I18n.T("Zed Typst に切り替え","Switch to Zed Typst");
            change.Enabled=!busy&&(!s.tabs||Manager.Official!=null);
            versions.Enabled=!busy&&!Manager.Pending;
            previous.Enabled=!busy&&s.previous!=null;
            log.Left=(int)((ready?284:97)*scale);
            ClientSize=new Size((int)(480*scale),(int)((ready?229:167+extra)*scale));
            status.Top=(int)((ready?119:70+extra)*scale);
            bar.Top=(int)((ready?163:116+extra)*scale);
            foreach(Control c in Controls)if(c is LinkLabel)c.Top=(int)((ready?188:132+extra)*scale);
        }
        if(changed||waiting||busy||done){
            var n=Manager.Status();
            // Don't repeat a previous session's update message on every launch.
            string idle=Manager.Pending?Manager.RestartMessage:!ready?I18n.T("ダウンロード   約 144 MB","Download   About 144 MB"):s.tabs?Manager.Integrated?I18n.T("既存の Zed に導入済み","Installed in the existing Zed folder"):
                I18n.T("原稿のプレビュー　F8  /  Ctrl+K → V","Preview   F8  /  Ctrl+K → V"):I18n.T("Zed Typst の自動更新を停止中","Zed Typst updates paused");
            if(!busy&&Manager.Pending)status.Text=Manager.RestartMessage;
            else if(busy)status.Text=n!=null&&n.percent<100?n.text:I18n.T("確認中…","Checking…");
            else if(n!=null&&(waiting||done||n.error))status.Text=n.text;
            else status.Text=idle;
            bar.Visible=busy;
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
