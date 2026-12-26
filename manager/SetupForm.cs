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
    readonly CheckBox here=new CheckBox();
    readonly ProgressBar progress=new ProgressBar();
    readonly Button browse=new Button(),action=new Button();
    readonly LinkLabel language=new LinkLabel(),manage=new LinkLabel();
    readonly Timer timer=new Timer{Interval=400};
    bool ready,repair;
    Process job;

    static string T(string ja,string en){return I18n.T(ja,en);}
    void Place(Control item,int x,int y,int w,int h){
        item.Bounds=new Rectangle(x,y,w,h);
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
        Text="Zed Typst Setup "+Manager.AppVersion;
        Icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        AutoScaleDimensions=new SizeF(96,96);AutoScaleMode=AutoScaleMode.Dpi;
        Font=new Font("Yu Gothic UI",10);
        FormBorderStyle=FormBorderStyle.FixedSingle;MaximizeBox=false;
        StartPosition=FormStartPosition.CenterScreen;
        BackColor=Color.White;ForeColor=Color.FromArgb(27,39,43);
        ClientSize=new Size(536,263);
        heading.Font=new Font(Font.FontFamily,13,FontStyle.Bold);
        Place(heading,22,16,475,32);
        Place(caption,23,58,471,23);
        folder.Text=Manager.Root;
        Place(folder,24,85,372,28);
        Style(browse,false);
        Place(browse,406,82,106,33);
        Place(here,24,120,488,28);
        status.ForeColor=Color.FromArgb(77,91,96);
        status.AutoEllipsis=true;status.UseMnemonic=false;
        Place(status,23,151,490,45);
        progress.Visible=false;
        Place(progress,24,198,488,5);
        foreach(var link in new[]{language,manage}){
            link.LinkColor=accent;link.ActiveLinkColor=ForeColor;
            link.LinkBehavior=LinkBehavior.HoverUnderline;
        }
        Place(language,22,219,97,25);
        Place(manage,135,219,190,25);
        Style(action,true);
        Place(action,337,211,175,36);
        AcceptButton=action;
        browse.Click+=(o,e)=>Safe(Browse);
        language.LinkClicked+=(o,e)=>Safe(()=>{I18n.Switch();RefreshPage();});
        manage.LinkClicked+=(o,e)=>Safe(()=>{
            if(!repair){Manager.OpenManager();Close();return;}
            if(MessageBox.Show(this,T("Zed を終了し、元の公式 Zed を復元しますか？","Close Zed first. Restore the original Zed executable?"),
                Text,MessageBoxButtons.YesNo,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2)!=DialogResult.Yes)return;
            if(Manager.RestoreFromSetup()!=0)throw new IOException(T("更新の終了を待ってください。","Wait for the update to finish."));
            RefreshPage();
            status.Text=T("公式 Zed を復元しました。","Official Zed restored.");
        });
        action.Click+=(o,e)=>Safe(Start);
        timer.Tick+=(o,e)=>Safe(Poll);
        FormClosing+=(o,e)=>{if(job!=null&&!job.HasExited&&e.CloseReason==CloseReason.UserClosing)e.Cancel=true;};
        FormClosed+=(o,e)=>{timer.Dispose();if(job!=null)job.Dispose();};
        RefreshPage();
#if TEST
        Shown+=(o,e)=>BeginInvoke(new Action(TestForm));
#endif
    }
    void Safe(Action callback){
        try{callback();}
        catch(Exception err){MessageBox.Show(this,err.GetBaseException().Message,Text,MessageBoxButtons.OK,MessageBoxIcon.Warning);}
    }
    void RefreshPage(){
        ready=Manager.State().current!=null||Manager.Integrated;
        repair=ready&&Manager.MissingManager();
        if(ready)folder.Text=Manager.InstallDir;
        heading.Text=repair?T("Zed Typst の復旧","Recover Zed Typst"):ready?T("Zed Typst はインストール済みです","Zed Typst is installed"):T("Zed Typst のインストール","Install Zed Typst");
        caption.Text=T("インストール先","Installation folder");
        browse.Text=T("参照…","Browse…");
        folder.ReadOnly=ready;
        browse.Visible=!ready;
        folder.Width=ready?browse.Right-folder.Left:browse.Left-folder.Left-10;
        here.Visible=!ready&&File.Exists(Manager.InstallPath);
        here.Text=T("既存の Zed に導入する","Install in existing Zed");
        language.Text=I18n.English?"日本語":"English";
        manage.Text=repair?T("公式 Zed に戻す","Restore official Zed"):T("Manager を開く","Open Manager");
        manage.Visible=ready&&(!repair||Manager.Integrated);
        action.Text=!ready?T("インストール","Install"):Manager.State().tabs?T("Zed Typst を起動","Open Zed Typst"):T("公式 Zed を起動","Open official Zed");
        if(repair)action.Text=T("再インストール","Reinstall");
        status.Text=repair?T("Manager を復元できます。","Reinstall to restore Manager."):ready?T("次回からはスタートメニューから起動できます。","You can open the editor and Manager from Start."):
            T("アプリ本体の保存先です。設定はユーザーごとに保存されます。","Settings stay in your Windows user profile.");
    }
    void Browse(){
        using(var picker=new FolderBrowserDialog{Description=T("インストール先のフォルダーを選択","Choose an installation folder"),ShowNewFolderButton=true}){
            picker.SelectedPath=Directory.Exists(folder.Text)?folder.Text:Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            if(picker.ShowDialog(this)!=DialogResult.OK)return;
            var path=picker.SelectedPath;
            if(!String.Equals(path,Manager.Root,StringComparison.OrdinalIgnoreCase)&&
                (Directory.GetParent(path)==null||Directory.EnumerateFileSystemEntries(path).Any()))
                path=Path.Combine(path,"ZedTypst");
            folder.Text=path;
            folder.SelectionStart=folder.TextLength;
            folder.ScrollToCaret();
        }
    }
    void Start(){
        if(job!=null)return;
        if(ready&&!repair){Manager.Launch(null);Close();return;}
        if(!ready&&Manager.State().current!=null){RefreshPage();return;}
        job=Manager.StartInstall(folder.Text.Trim(),here.Checked,repair);
        manage.Enabled=folder.Enabled=browse.Enabled=here.Enabled=action.Enabled=language.Enabled=false;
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
        manage.Enabled=folder.Enabled=browse.Enabled=here.Enabled=action.Enabled=language.Enabled=true;
        progress.Visible=false;
        RefreshPage();
        if(code==20)status.Text=T("別の更新処理が進行中です。","Another update is running.");
        else if(note!=null&&(note.error||!ready))status.Text=note.text;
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
            if(repair&&Manager.Integrated&&(!manage.Visible||manage.Text!=T("公式 Zed に戻す","Restore official Zed")||
                action.Text!=T("再インストール","Reinstall")))throw new Exception("Recovery choices missing");
            foreach(Control control in Controls)
                if(control.Visible&&!ClientRectangle.Contains(control.Bounds))throw new Exception("Clipped "+control.Text);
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
