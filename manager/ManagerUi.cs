// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;
using Microsoft.Win32;

internal class ManagerWindow : Form {
    internal readonly float ScaleFactor;
    internal int Px(int n){return (int)Math.Round(n*ScaleFactor);}
    internal Rectangle Box(int x,int y,int w,int h){return Rectangle.FromLTRB(Px(x),Px(y),Px(x+w),Px(y+h));}
    internal readonly Font Small,Heading,Symbols,Arrow;
    internal readonly Color Ink,Muted,Line,Surface,Accent,OnAccent,Hover,Error;
    internal readonly bool Contrast,Dark;

    [System.Runtime.InteropServices.DllImport("dwmapi.dll")]
    static extern int DwmSetWindowAttribute(IntPtr hwnd,int attribute,ref int value,int size);

    internal ManagerWindow(){
        AutoScaleMode=AutoScaleMode.None;
        using(var g=Graphics.FromHwnd(IntPtr.Zero))ScaleFactor=g.DpiX/96f;
        Contrast=SystemInformation.HighContrast;
        try{
            Dark=!Contrast && (int)Registry.GetValue(
                @"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize","AppsUseLightTheme",1)==0;
        }catch(Exception){Dark=false;}
#if TEST
        var mode=Environment.GetEnvironmentVariable("ZTM_UI_THEME");
        if(mode!=null){Contrast=mode=="contrast";Dark=mode=="dark";}
        int scale;
        if(int.TryParse(Environment.GetEnvironmentVariable("ZTM_UI_PERCENT"),out scale)&&scale>=100&&scale<=250)
            ScaleFactor=scale/100f;
#endif
        Ink=Tone(0x1b2326,0xf5f5f5,SystemColors.WindowText);
        Muted=Tone(0x546169,0xbfc6cc,SystemColors.WindowText);
        Surface=Tone(0xffffff,0x2d3033,SystemColors.Window);
        Line=Tone(0xdce1e4,0x474a4c,SystemColors.WindowText);
        Accent=Tone(0x006b60,0x6ce1cb,SystemColors.Highlight);
        OnAccent=Tone(0xffffff,0x072d28,SystemColors.HighlightText);
        Hover=Tone(0xe6edee,0x404548,SystemColors.Control);
        Error=Tone(0xa72b23,0xffb4aa,SystemColors.WindowText);
        BackColor=Tone(0xf6f7f8,0x202325,SystemColors.Window);
        ForeColor=Ink;
        string family=I18n.English?"Segoe UI":"Yu Gothic UI";
        Font=new Font(family,14*ScaleFactor,GraphicsUnit.Pixel);
        Small=new Font(family,12.5f*ScaleFactor,GraphicsUnit.Pixel);
        Heading=new Font(I18n.English?"Segoe UI Semibold":family,21*ScaleFactor,
            I18n.English?FontStyle.Regular:FontStyle.Bold,GraphicsUnit.Pixel);
        Symbols=new Font("Segoe MDL2 Assets",17*ScaleFactor,GraphicsUnit.Pixel);
        Arrow=new Font("Segoe MDL2 Assets",12*ScaleFactor,GraphicsUnit.Pixel);
        DoubleBuffered=true;
        MaximizeBox=false;
        Icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath);
    }
    protected override void OnHandleCreated(EventArgs e){
        base.OnHandleCreated(e);
        if(Dark){int on=1;DwmSetWindowAttribute(Handle,20,ref on,4);}
    }
    protected override void Dispose(bool disposing){
        base.Dispose(disposing);
        if(disposing){Small.Dispose();Heading.Dispose();Symbols.Dispose();Arrow.Dispose();}
    }
    Color Tone(int light,int dark,Color hc){return Contrast?hc:Color.FromArgb((Dark?dark:light)|unchecked((int)0xff000000));}

    internal T Place<T>(T c,int x,int y,int w,int h) where T:Control{
        c.Bounds=Box(x,y,w,h);
        c.TabIndex=Controls.Count;
        Controls.Add(c);
        return c;
    }
    internal void Round(Graphics g,Rectangle box,int radius,Color fill,Color edge){
        int d=Math.Min(Px(radius)*2,box.Height-1);
        box.Width--;box.Height--;
        using(var shape=new GraphicsPath()){
            shape.AddArc(box.Left,box.Top,d,d,180,90);
            shape.AddArc(box.Right-d,box.Top,d,d,270,90);
            shape.AddArc(box.Right-d,box.Bottom-d,d,d,0,90);
            shape.AddArc(box.Left,box.Bottom-d,d,d,90,90);
            shape.CloseFigure();
            var old=g.SmoothingMode;
            g.SmoothingMode=SmoothingMode.AntiAlias;
            using(var b=new SolidBrush(fill))g.FillPath(b,shape);
            using(var p=new Pen(edge))g.DrawPath(p,shape);
            g.SmoothingMode=old;
        }
    }
    internal static void Draw(Graphics g,string text,Font font,Rectangle bounds,Color color,TextFormatFlags align){
        TextRenderer.DrawText(g,text,font,bounds,color,align|TextFormatFlags.VerticalCenter|
            TextFormatFlags.SingleLine|TextFormatFlags.NoPrefix|TextFormatFlags.NoPadding|TextFormatFlags.EndEllipsis);
    }
    internal enum Kind{Normal,Primary,Quiet}
    internal sealed class Command : Button {
        readonly ManagerWindow ui;
        readonly Kind kind;
        readonly string glyph;
        internal Command(ManagerWindow owner,string label,Kind style=Kind.Normal,string icon=null){
            ui=owner;kind=style;glyph=icon;Text=label;
            FlatStyle=FlatStyle.Flat;FlatAppearance.BorderSize=0;
            UseMnemonic=false;UseVisualStyleBackColor=false;
            Cursor=Cursors.Hand;DoubleBuffered=true;
        }
        protected override void OnPaint(PaintEventArgs e){
            var g=e.Graphics;
            bool strong=kind==Kind.Primary&&Enabled;
            bool quiet=kind==Kind.Quiet;
            bool hover=Enabled&&ClientRectangle.Contains(PointToClient(Cursor.Position));
            Color bg=strong?ui.Accent:quiet?BackColor:ui.Surface;
            Color fg=strong?ui.OnAccent:Enabled?ui.Ink:SystemColors.GrayText;
            if(!ui.Contrast&&hover)
                bg=strong?ControlPaint.Dark(bg,Capture ? .16f : .04f):Capture?ui.Line:ui.Hover;
            if(!quiet||hover)ui.Round(g,ClientRectangle,5,bg,strong||quiet?bg:ui.Line);
            bool leading=quiet&&glyph!=null;
            int shift=glyph==null?0:ui.Px(leading?28:23);
            var rect=ClientRectangle;
            rect.Width-=shift;
            if(leading)rect.X+=shift;
            Draw(g,Text,Font,rect,fg,TextFormatFlags.HorizontalCenter);
            if(glyph!=null){
                int textWidth=TextRenderer.MeasureText(g,Text,Font,Size.Empty,TextFormatFlags.NoPadding).Width;
                int margin=Math.Max(0,(Width-shift-textWidth)/2);
                var icon=new Rectangle(leading?margin:Width-margin-ui.Px(16),0,ui.Px(leading?23:16),Height);
                Draw(g,glyph,leading?ui.Symbols:ui.Arrow,icon,leading&&Enabled?ui.Muted:fg,TextFormatFlags.HorizontalCenter);
            }
            if(Focused&&ShowFocusCues)ControlPaint.DrawFocusRectangle(g,Rectangle.Inflate(ClientRectangle,-3,-3),fg,bg);
        }
    }

    // Keep native checkbox semantics, keyboard handling and accessibility.
    internal sealed class AutoSwitch:CheckBox {
        readonly ManagerWindow ui;
        internal AutoSwitch(ManagerWindow owner){
            ui=owner;BackColor=ui.Surface;Cursor=Cursors.Hand;DoubleBuffered=true;
            Text=I18n.T("自動更新（6時間ごと）","Auto-update every 6 hours");
            AccessibleName=Text;
        }
        protected override void OnPaint(PaintEventArgs e){
            var g=e.Graphics;
            Color fg=Enabled?ui.Ink:SystemColors.GrayText;
            if(Enabled&&ClientRectangle.Contains(PointToClient(Cursor.Position)))g.Clear(ui.Hover);
            Draw(g,"\uE81C",ui.Symbols,ui.Box(12,0,28,50),Enabled?ui.Muted:fg,TextFormatFlags.HorizontalCenter);
            Draw(g,Text,Font,ui.Box(52,0,288,50),fg,TextFormatFlags.Left);
            string state=Checked?I18n.T("オン","On"):I18n.T("オフ","Off");
            Draw(g,state,Font,ui.Box(345,0,78,50),fg,TextFormatFlags.Right);
            var track=ui.Box(435,15,40,20);
            var fill=Checked?(Enabled?ui.Accent:SystemColors.GrayText):ui.Surface;
            ui.Round(g,track,10,fill,Checked?fill:fg);
            g.SmoothingMode=SmoothingMode.AntiAlias;
            using(var b=new SolidBrush(Checked?ui.OnAccent:fg))
                g.FillEllipse(b,ui.Box(Checked?459:439,19,12,12));
            if(Focused&&ShowFocusCues)ControlPaint.DrawFocusRectangle(g,Rectangle.Inflate(ClientRectangle,-3,-3),fg,BackColor);
        }
    }
}
