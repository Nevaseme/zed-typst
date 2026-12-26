// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Drawing;
using System.Threading.Tasks;
using System.Windows.Forms;

internal sealed class Versions:Form {
    readonly ListBox list=new ListBox{Dock=DockStyle.Fill,DisplayMember="Title",IntegralHeight=false};
    readonly Label hint=new Label{Dock=DockStyle.Top,Height=38,TextAlign=ContentAlignment.MiddleLeft};
    readonly Button back=new Button{AutoSize=true,Text=I18n.T("前へ","Previous")};
    readonly Button more=new Button{AutoSize=true,Text=I18n.T("次へ","Next")};
    readonly Button use=new Button{AutoSize=true,Text=I18n.T("選択","Select"),DialogResult=DialogResult.OK};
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
        Font=new Font("Yu Gothic UI",10);
        StartPosition=FormStartPosition.CenterParent;
        AutoScaleDimensions=new SizeF(96,96);AutoScaleMode=AutoScaleMode.Dpi;
        MinimizeBox=false;MaximizeBox=false;FormBorderStyle=FormBorderStyle.FixedDialog;
        ClientSize=new Size(500,350);Padding=new Padding(14);
        var row=new FlowLayoutPanel{Dock=DockStyle.Bottom,Height=44,FlowDirection=FlowDirection.RightToLeft,Padding=new Padding(0,6,0,0)};
        row.Controls.AddRange(new Control[]{use,more,back});
        Controls.AddRange(new Control[]{list,hint,row});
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
