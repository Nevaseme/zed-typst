// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Windows.Forms;

internal sealed class SetupForm:Form {
    readonly Color accent=Color.FromArgb(10,99,87);
    readonly Label heading=new Label(),caption=new Label(),status=new Label();
    readonly TextBox folder=new TextBox();
    readonly RadioButton here=new RadioButton(),separate=new RadioButton{Checked=true};
    readonly CheckBox explorer=new CheckBox();
    readonly Button choose=new Button();
    string editor;
    readonly ProgressBar progress=new ProgressBar();
    readonly Button browse=new Button(),action=new Button();
    readonly LinkLabel language=new LinkLabel(),manage=new LinkLabel();
    readonly Button fix=new Button(),remove=new Button(),current=new Button();
    readonly Timer timer=new Timer{Interval=400};
    bool ready,repair,upgrade;
    Process job;
    readonly float scale;

    static string T(string ja,string en){return I18n.T(ja,en);}
    int Pixels(int value){return (int)Math.Round(value*scale);}
    void Place(Control item,int x,int y,int w,int h){
        item.Bounds=new Rectangle(Pixels(x),Pixels(y),Pixels(w),Pixels(h));
        Controls.Add(item);
    }
    void Style(Button button,bool primary){
        button.Cursor=Cursors.Hand;
        button.FlatStyle=FlatStyle.Flat;
        button.BackColor=primary?accent:Color.White;
        button.ForeColor=primary?Color.White:ForeColor;
        button.FlatAppearance.BorderColor=primary?accent:Color.FromArgb(190,201,204);
    }
    internal SetupForm(){
        SuspendLayout();
        Text="Vez Setup "+Manager.AppVersion;
        Icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        // The manifest is system-DPI aware. Scale the client area and the
        // controls together, including controls hidden on the initial page.
        AutoScaleMode=AutoScaleMode.None;
        using(var screen=Graphics.FromHwnd(IntPtr.Zero))scale=screen.DpiX/96f;
        Font=new Font("Yu Gothic UI",10);
        FormBorderStyle=FormBorderStyle.FixedSingle;MaximizeBox=false;
        StartPosition=FormStartPosition.CenterScreen;
        BackColor=Color.White;ForeColor=Color.FromArgb(27,39,43);
        ClientSize=new Size(Pixels(536),Pixels(337));
        heading.Font=new Font(Font.FontFamily,13,FontStyle.Bold);
        Place(heading,22,16,475,32);
        Place(caption,23,58,471,23);
        folder.Text=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Programs","Vez");
        Place(folder,24,85,372,28);
        Style(browse,false);
        Place(browse,406,82,106,33);
        Place(separate,24,121,488,27);
        Place(here,24,152,339,28);
        Style(choose,false);Place(choose,375,150,137,32);
        editor=File.Exists(Manager.InstallPath)?Manager.InstallPath:null;
        choose.Click+=(o,e)=>Safe(()=>{
            string path=Manager.PickEditor(this);
            if(path!=null){editor=path;here.Checked=true;ShowChoice();}
        });
        here.CheckedChanged+=(o,e)=>{if(!ready)ShowChoice();};
        Place(explorer,24,185,488,27);
        explorer.Click+=(o,e)=>Safe(()=>{
            if(!ready)return;
            try{Manager.Maintain(explorer.Checked?"explorer-on":"explorer-off");}
            finally{RefreshPage();}
        });
        status.ForeColor=Color.FromArgb(77,91,96);
        status.AutoEllipsis=true;status.UseMnemonic=false;
        Place(status,23,222,490,47);
        progress.Visible=false;
        Place(progress,24,271,488,5);
        foreach(var link in new[]{language,manage}){
            link.LinkColor=accent;link.ActiveLinkColor=ForeColor;
            link.LinkBehavior=LinkBehavior.HoverUnderline;
        }
        Place(language,22,293,97,25);
        Place(manage,119,293,212,25);
        Place(fix,24,134,107,34);
        Place(remove,141,134,164,34);
        Place(current,315,134,197,34);
        Style(fix,false);Style(remove,false);Style(current,false);
        current.Click+=(o,e)=>Safe(()=>Start(false,true));
        fix.Click+=(o,e)=>Safe(()=>{
            if(MessageBox.Show(this,T("最新版で修復しますか？ 原稿と設定は残ります。","Repair with the latest release? Documents and settings will be kept."),
               Text,MessageBoxButtons.OKCancel,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2)==DialogResult.OK)Start(true);
        });
        remove.Click+=(o,e)=>Safe(()=>{
            Manager.Maintain("uninstall");
            if(Manager.State().current==null)Close();
        });
        Style(action,true);
        Place(action,337,285,175,36);
        AcceptButton=action;
        browse.Click+=(o,e)=>Safe(Browse);
        language.LinkClicked+=(o,e)=>Safe(()=>{Manager.Maintain("language");RefreshPage();});
        manage.LinkClicked+=(o,e)=>Safe(()=>{
            if(!Manager.Integrated){
                Manager.Maintain("tabs");
                RefreshPage();
                return;
            }
            if(Manager.RestoreFromSetup()!=0)throw new IOException(T("更新の終了を待ってください。","Wait for the update to finish."));
            if(Manager.Integrated)return;
            RefreshPage();
            status.Text=T("公式 Zed を復元しました。","Official Zed restored.");
        });
        action.Click+=(o,e)=>Safe(()=>Start(false));
        AllowDrop=true;
        DragEnter+=(o,e)=>{if(ready&&!repair&&job==null&&e.Data.GetDataPresent(DataFormats.FileDrop))e.Effect=DragDropEffects.Copy;};
        DragDrop+=(o,e)=>Safe(()=>{
            var files=(string[])e.Data.GetData(DataFormats.FileDrop);
            if(ready&&!repair&&job==null&&files.Length==1){Manager.Launch(files[0]);Close();}
        });
        timer.Tick+=(o,e)=>Safe(Poll);
        FormClosing+=(o,e)=>{if(job!=null&&!job.HasExited&&e.CloseReason==CloseReason.UserClosing)e.Cancel=true;};
        FormClosed+=(o,e)=>{timer.Dispose();if(job!=null)job.Dispose();};
        RefreshPage();
        ResumeLayout(true);
#if TEST
        Shown+=(o,e)=>BeginInvoke(new Action(TestForm));
#endif
    }
    void Safe(Action callback){
        try{callback();}
        catch(Exception err){MessageBox.Show(this,err.GetBaseException().Message,Text,MessageBoxButtons.OK,MessageBoxIcon.Warning);}
    }
    void RefreshPage(){
        var state=Manager.State();
        ready=state.current!=null||Manager.Integrated;
        bool legacy;
        repair=Manager.NeedsRepair(state.current,out legacy);
#if SETUP
        upgrade=ready&&!repair&&Manager.NeedsFeedUpdate(state.current);
#else
        upgrade=false;
#endif
        if(ready)folder.Text=Manager.InstallDir;
        heading.Text=repair?T("Vez の復旧","Recover Vez"):ready?T("Vez はインストール済みです","Vez is installed"):T("Vez のインストール","Install Vez");
        caption.Text=T("インストール先","Installation folder");
        browse.Text=T("参照…","Browse…");
        folder.ReadOnly=ready;
        browse.Visible=!ready;
        folder.Width=ready?browse.Right-folder.Left:browse.Left-folder.Left-Pixels(10);
        separate.Visible=here.Visible=choose.Visible=!ready;
        separate.Text=T("別のエディタとして追加する","Install as a separate editor");
        explorer.Text=T("右クリックメニューに「Vez で開く」を追加","Add “Open with Vez” to the right-click menu");
        explorer.Visible=!ready||(!repair&&!Manager.Integrated&&state.tabs);
        explorer.Enabled=job==null;
        if(ready)explorer.Checked=!repair&&!Manager.Integrated&&state.tabs&&Manager.ExplorerMenuEnabled();
        choose.Text=T("Zed.exe を選択…","Select Zed.exe…");
        here.Text=T("今の Zed を置き換える","Replace existing Zed");
        language.Text=I18n.English?"日本語":"English";
        manage.Text=Manager.Integrated?T("公式 Zed に戻す","Restore official Zed"):T("Vez に戻す","Switch to Vez");
        manage.Visible=Manager.Integrated||(ready&&!repair&&!state.tabs);
        fix.Text=T("修復","Repair");
        remove.Text=T("アンインストール","Uninstall");
        fix.Visible=remove.Visible=ready&&!repair;
        current.Visible=ready&&!repair&&state.usePrevious;
        current.Text=T("新しい版に戻す","Return to newer version");
        action.Text=!ready?T("インストール","Install"):state.tabs?T("Vez を起動","Open Vez"):T("公式 Zed を起動","Open official Zed");
        if(repair)action.Text=T("再インストール","Reinstall");
        status.Text=repair?T("インストールを修復できます。","Reinstall to repair Vez."):ready?T("スタートメニューからも起動できます。","You can also open the editor from Start."):
            T("アプリ本体の保存先です。設定はユーザーごとに保存されます。","Settings stay in your Windows user profile.");
        if(legacy||upgrade){
            heading.Text=T("Vez の更新","Update Vez");
            action.Text=T("更新","Update");
            status.Text=T("この Setup から旧版を更新できます。","Use Setup to update the older installation.");
        }
        if(!ready)ShowChoice();
    }
    void ShowChoice(){
        explorer.Enabled=!here.Checked&&job==null;
        status.Text=!here.Checked?T("今の Zed と設定はそのまま残ります。","Your current Zed and its settings stay in place."):
            editor==null?T("置き換える公式 Zed の Zed.exe を選択してください。","Select the installed Zed.exe to replace."):
            T("設定と拡張機能を引き継ぎます。","Your settings and extensions will be copied.")+Environment.NewLine+editor;
    }
    void Browse(){
        using(var picker=new FolderBrowserDialog{Description=T("インストール先のフォルダーを選択","Choose an installation folder"),ShowNewFolderButton=true}){
            picker.SelectedPath=Directory.Exists(folder.Text)?folder.Text:Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            if(picker.ShowDialog(this)!=DialogResult.OK)return;
            var path=picker.SelectedPath;
            if(!String.Equals(path,Manager.Root,StringComparison.OrdinalIgnoreCase)&&
                (Directory.GetParent(path)==null||Directory.EnumerateFileSystemEntries(path).Any()))
                path=Path.Combine(path,"Vez");
            folder.Text=path;
            folder.SelectionStart=folder.TextLength;
            folder.ScrollToCaret();
        }
    }
    void Start(bool forceRepair,bool returnToCurrent=false){
        if(job!=null)return;
        if(ready&&!repair&&!upgrade&&!forceRepair&&!returnToCurrent){Manager.Launch(null);Close();return;}
        if(!ready&&Manager.State().current!=null){RefreshPage();return;}
        if(!ready&&here.Checked&&editor==null){
            editor=Manager.PickEditor(this);
            if(editor==null)return;
            ShowChoice();
        }
        job=Manager.StartInstall(folder.Text.Trim(),here.Checked,repair||forceRepair,editor,returnToCurrent,upgrade);
        explorer.Enabled=false;
        fix.Enabled=remove.Enabled=current.Enabled=false;
        separate.Enabled=choose.Enabled=manage.Enabled=folder.Enabled=browse.Enabled=here.Enabled=action.Enabled=language.Enabled=false;
        status.Text=T("確認中…","Checking…");
        progress.Style=ProgressBarStyle.Marquee;
        progress.Visible=true;
        timer.Start();
    }
    void Poll(){
        if(job==null)return;
        bool done=job.HasExited;
        var note=Manager.Status();
        if(!done){
            if(note!=null&&!note.error&&note.percent<100){
                status.Text=note.text;
                if(note.percent>=4){progress.Style=ProgressBarStyle.Continuous;progress.Value=note.percent;}
            }
            return;
        }
        timer.Stop();
        int code=job.ExitCode;
        job.Dispose();job=null;
        fix.Enabled=remove.Enabled=current.Enabled=true;
        separate.Enabled=choose.Enabled=manage.Enabled=folder.Enabled=browse.Enabled=here.Enabled=action.Enabled=language.Enabled=true;
        progress.Visible=false;
        bool addMenu=code==0&&!ready&&separate.Checked&&explorer.Checked;
        RefreshPage();
        if(addMenu&&ready&&!repair&&!Manager.Integrated){
            Safe(()=>Manager.Maintain("explorer-on"));
            RefreshPage();
        }
        if(code==20)status.Text=T("別の更新処理が進行中です。","Another update is running.");
        else if(note!=null&&(note.error||!ready||Manager.Pending))status.Text=note.text;
        else if(code!=0)status.Text=T("インストールできませんでした。","Installation failed.");
        if(note!=null&&note.error)MessageBox.Show(this,note.text,Text,MessageBoxButtons.OK,MessageBoxIcon.Warning);
    }
#if TEST
    void TestForm(){
        string installed=Environment.GetEnvironmentVariable("ZTM_LAYOUT_STATE");
        if(String.IsNullOrEmpty(installed)&&Environment.GetEnvironmentVariable("ZTM_CAPTURE")!="1")return;
        try{
            if(!String.IsNullOrEmpty(installed)){
                if(!I18n.English||action.Text!="Install"||folder.ReadOnly||!browse.Visible||manage.Visible)
                    throw new Exception("Incorrect initial Setup state");
                if(!explorer.Visible||!explorer.Enabled||explorer.Checked)throw new Exception("Explorer must be opt-in");
                here.Checked=true;
                if(explorer.Enabled)throw new Exception("Explorer enabled for replacement");
                separate.Checked=true;
                if(!explorer.Enabled)throw new Exception("Explorer disabled for separate installation");
                Size before=ClientSize;
                WindowState=FormWindowState.Minimized;
                File.Copy(installed,Path.Combine(Manager.Root,"state.json"));
                RefreshPage();
                WindowState=FormWindowState.Normal;
                RefreshPage();
                if(!ready||browse.Visible||!folder.ReadOnly||ClientSize!=before)
                    throw new Exception("Incorrect installed Setup state");
                File.WriteAllText(Path.Combine(Manager.Root,"layout.txt"),"Setup restore "+ClientSize);
            }
            if(Manager.Integrated&&(explorer.Visible||!manage.Visible||manage.Text!=T("公式 Zed に戻す","Restore official Zed")||
                (repair&&action.Text!=T("再インストール","Reinstall"))))throw new Exception("Recovery choices missing");
            if(ready&&!repair&&(!fix.Visible||!remove.Visible||current.Visible!=Manager.State().usePrevious))
                throw new Exception("Maintenance actions missing");
            if(Environment.GetEnvironmentVariable("ZTM_TEST_FEED_UPGRADE")=="1"&&
                (repair||!upgrade||action.Text!=T("更新","Update")))throw new Exception("Missing feed update action");
            if(Environment.GetEnvironmentVariable("ZTM_TEST_LEGACY")=="1"&&
                (!repair||manage.Visible||action.Text!=T("更新","Update")))throw new Exception("Missing legacy update action");
            foreach(Control control in Controls)
                if(control.Visible&&!ClientRectangle.Contains(control.Bounds))throw new Exception("Clipped "+control.Text+" "+control.Bounds+" in "+ClientSize);
            using(var img=new Bitmap(Width,Height)){
                DrawToBitmap(img,new Rectangle(0,0,Width,Height));
                img.Save(Path.Combine(Manager.Root,"setup.png"));
            }
            File.WriteAllText(Path.Combine(Manager.Root,"layout.ok"),"pass");
        }catch(Exception e){File.WriteAllText(Path.Combine(Manager.Root,"layout-error.txt"),e.Message);}
        Close();
    }
#endif
}
