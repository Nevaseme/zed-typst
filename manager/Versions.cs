// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Drawing;
using System.Threading.Tasks;
using System.Windows.Forms;

internal sealed class Versions:ManagerWindow {
    readonly ListBox list=new ListBox{DisplayMember="Title",IntegralHeight=false,BorderStyle=BorderStyle.FixedSingle};
    readonly Label hint=new Label{TextAlign=ContentAlignment.MiddleLeft,AutoEllipsis=true,UseMnemonic=false};
    readonly Command back,more,use;
    readonly string current;
    int page;
    sealed class Choice {
        public string Title{get;set;}
        public string Tag{get;set;}
    }
    internal string Selected {get{return ((Choice)list.SelectedItem).Tag;}}
    internal Versions(string tag){
        current=tag;
        Text=I18n.T("バージョンを選択","Choose version");
        StartPosition=FormStartPosition.CenterParent;
        MinimizeBox=false;MaximizeBox=false;FormBorderStyle=FormBorderStyle.FixedDialog;
        ClientSize=Box(0,0,516,356).Size;
        list.BackColor=Surface;list.ForeColor=Ink;
        Place(hint,20,10,476,36);
        Place(list,20,52,476,232);
        back=Place(new Command(this,I18n.T("前へ","Previous")),20,300,92,36);
        more=Place(new Command(this,I18n.T("次へ","Next")),120,300,92,36);
        use=Place(new Command(this,I18n.T("選択","Select"),Kind.Primary),380,300,116,36);
        use.DialogResult=DialogResult.OK;
        AcceptButton=use;
        back.Click+=(o,e)=>ShowPage(page-1);
        more.Click+=(o,e)=>ShowPage(page+1);
        list.SelectedIndexChanged+=(o,e)=>use.Enabled=list.SelectedItem!=null&&Selected!=current;
        Shown+=(o,e)=>ShowPage(1);
    }
    async void ShowPage(int index){
        list.Items.Clear();
        back.Enabled=more.Enabled=use.Enabled=false;
        hint.Text=I18n.T("リリースを取得中…","Loading releases…");
        try{
            var releases=await Task.Run(()=>Feed.History(index));
            if(IsDisposed||Disposing)return;
            page=index;
            foreach(var release in releases){
                try{Feed.Validate(release);}catch(System.IO.InvalidDataException){continue;}
                list.Items.Add(new Choice{Tag=release.tag_name,Title=Feed.Label(release)});
                if(release.tag_name==current)list.SelectedIndex=list.Items.Count-1;
            }
            hint.Text=I18n.T("使用中　","Current  ")+current;
            more.Enabled=releases.Length==25;
        }catch(Exception e){
            if(IsDisposed||Disposing)return;
            hint.Text=e.GetBaseException().Message;
        }
        back.Enabled=page>1;
    }
}
