// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows.Forms;
using System.Web.Script.Serialization;

namespace TypstTools {
    internal class ToolForm:Form {
        public string Result="";
        protected readonly FlowLayoutPanel TopBar=new FlowLayoutPanel{Dock=DockStyle.Top,AutoSize=true,Padding=new Padding(8)};
        protected readonly FlowLayoutPanel Footer=new FlowLayoutPanel{Dock=DockStyle.Bottom,AutoSize=true,Padding=new Padding(8),FlowDirection=FlowDirection.RightToLeft};
        protected readonly Label Status=new Label{Dock=DockStyle.Bottom,Height=32,Padding=new Padding(12,4,0,0),AutoEllipsis=true};
        protected readonly Panel Body=new Panel{Dock=DockStyle.Fill,Padding=new Padding(12,0,12,0)};
        protected ToolForm(string title){
            AutoScaleMode=AutoScaleMode.Dpi;AutoScaleDimensions=new SizeF(96,96);
            Font=new Font("Yu Gothic UI",10);BackColor=Color.White;
            Text=title+"  —  Zed Typst";StartPosition=FormStartPosition.CenterScreen;
            MinimumSize=new Size(560,390);ClientSize=new Size(838,548);
            Controls.Add(Body);Controls.Add(Status);Controls.Add(Footer);Controls.Add(TopBar);
            Icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            var close=Add(Footer,"キャンセル",()=>Close());CancelButton=close;
        }
        protected void Safe(Action action){
            try{action();}catch(Exception e){MessageBox.Show(this,e.GetBaseException().Message,Text,MessageBoxButtons.OK,MessageBoxIcon.Warning);}
        }
        protected Button Add(Control bar,string label,Action click,bool primary=false){
            var button=new Button{Text=label,AutoSize=true,Padding=new Padding(6,3,6,3),
                FlatStyle=FlatStyle.Flat,BackColor=primary?Color.FromArgb(8,97,84):Color.White,
                ForeColor=primary?Color.White:Color.FromArgb(26,47,52)};
            button.FlatAppearance.BorderColor=primary?button.BackColor:Color.FromArgb(203,213,218);
            button.Click+=(s,e)=>Safe(click);bar.Controls.Add(button);
            return button;
        }
        protected void Done(string text){Result=text;DialogResult=DialogResult.OK;Close();}
        protected static Label Caption(string text){
            return new Label{Text=text,AutoSize=true,Margin=new Padding(9,10,3,0)};
        }
    }

    internal static class Tables {
        internal const int MaxRows=5000,MaxCols=100,MaxCells=50000;
        internal static List<string[]> Parse(string raw,char sep){
            Program.Check(raw.Length<=4*1024*1024,"入力が大きすぎます（上限 4 MiB）。");
            var result=new List<string[]>();var row=new List<string>();var field=new StringBuilder();
            bool quoted=false,closed=false;
            int width=0;
            for(int i=0;i<=raw.Length;i++){
                bool end=i==raw.Length;
                char c=end?'\n':raw[i];
                if(quoted){
                    Program.Check(!end,"閉じていない引用符があります。");
                    if(c=='"'){
                        if(i+1<raw.Length&&raw[i+1]=='"'){field.Append('"');i++;}
                        else{quoted=false;closed=true;}
                    }else field.Append(c);
                    continue;
                }
                if(end&&field.Length==0&&row.Count==0&&!closed)break;
                if(c==sep||c=='\r'||c=='\n'){
                    row.Add(field.ToString());field.Clear();closed=false;
                    Program.Check(row.Count<=MaxCols,"100 列まで読み込めます。");
                    if(c!=sep){
                        if(c=='\r'&&i+1<raw.Length&&raw[i+1]=='\n')i++;
                        width=Math.Max(width,row.Count);
                        result.Add(row.ToArray());row.Clear();
                        Program.Check(result.Count<=MaxRows&&width*result.Count<=MaxCells,"上限は 5,000 行、合計 50,000 セルです。");
                    }
                }else{
                    Program.Check(!closed,"引用符の直後は区切り文字または改行にしてください。");
                    if(c=='"'&&field.Length==0)quoted=true;else field.Append(c);
                }
            }
            Program.Check(result.Count>0,"データが空です。");
            return result;
        }
        internal static string Table(List<string[]> rows,bool header){
            int n=rows.Max(r=>r.Length);
            var s=new StringBuilder("#table(\n  columns: "+n+",\n");
            for(int i=0;i<rows.Count;i++){
                bool head=i==0&&header;
                s.Append(head?"  table.header(":"  ");
                for(int j=0;j<n;j++){
                    string v=j<rows[i].Length?rows[i][j]:"";
                    if(j>0)s.Append(", ");
                    s.Append("[#text(").Append(head?"weight: \"bold\", ":"").Append(Program.Literal(v)).Append(")]");
                }
                s.Append(head?"),\n":",\n");
            }
            return s.Append(")").ToString();
        }
    }
    internal sealed class TableForm:ToolForm {
        readonly string directory;
        readonly DataGridView grid=new DataGridView{Dock=DockStyle.Fill,AllowUserToAddRows=true,
            AutoSizeColumnsMode=DataGridViewAutoSizeColumnsMode.Fill,BackgroundColor=Color.White,
            AllowUserToOrderColumns=true,BorderStyle=BorderStyle.FixedSingle,RowHeadersWidth=54};
        readonly CheckBox header=new CheckBox{Text="先頭行を見出しにする",Checked=true,AutoSize=true,Margin=new Padding(10,10,0,0)};
        public TableForm(string dir):base("表を挿入"){
            directory=dir;
            Add(TopBar,"CSV / TSV を開く",Import);
            Add(TopBar,"貼り付け",Paste);
            Add(TopBar,"＋ 列",NewColumn);
            Add(TopBar,"列を削除",()=>{if(grid.ColumnCount>1&&grid.CurrentCell!=null)grid.Columns.RemoveAt(grid.CurrentCell.ColumnIndex);});
            Add(TopBar,"行を挿入",()=>{
                int target=grid.CurrentCell==null?grid.RowCount-1:grid.CurrentCell.RowIndex;
                if(target==grid.NewRowIndex)grid.Rows.Add();else grid.Rows.Insert(target,1);
            });
            Add(TopBar,"行列を入れ替え",()=>{
                var r=Values();Program.Check(r.Count<=Tables.MaxCols,"転置すると 100 列を超えます。");
                Populate(Enumerable.Range(0,r[0].Length).Select(c=>r.Select(x=>x[c]).ToArray()).ToList());
            });
            TopBar.Controls.Add(header);
            Add(Footer,"原稿に挿入",()=>Done(Code()),true);
            Add(Footer,"Typst をコピー",()=>{Clipboard.SetText(Code());Status.Text="クリップボードにコピーしました。";});
            Add(Footer,".typ に保存",()=>{
                using(var dlg=new SaveFileDialog{InitialDirectory=directory,FileName="table.typ",Filter="Typst|*.typ"}){
                    if(dlg.ShowDialog(this)!=DialogResult.OK)return;
                    string content=Code();
                    Program.Check(!File.Exists(dlg.FileName),"新しいファイル名を指定してください。");
                    using(var output=new StreamWriter(new FileStream(dlg.FileName,FileMode.CreateNew,FileAccess.Write),Program.Utf8))output.Write(content);
                }
            });
            Body.Controls.Add(grid);
            grid.DefaultCellStyle.Padding=new Padding(3);
            grid.RowTemplate.Height=28;
            grid.ColumnHeadersHeight=28;
            grid.KeyDown+=(s,e)=>{if(e.Control&&e.KeyCode==Keys.V){e.SuppressKeyPress=true;Safe(Paste);}};
            grid.RowPostPaint+=(s,e)=>TextRenderer.DrawText(e.Graphics,(e.RowIndex+1).ToString(),Font,
                new Rectangle(e.RowBounds.Left,e.RowBounds.Top,45,e.RowBounds.Height),Color.DimGray,TextFormatFlags.Right|TextFormatFlags.VerticalCenter);
            grid.CellFormatting+=(s,e)=>{if(e.RowIndex==0&&header.Checked)e.CellStyle.BackColor=Color.FromArgb(221,243,238);};
            header.CheckedChanged+=(s,e)=>grid.Invalidate();
            Populate(new List<string[]>{new string[3],new string[3],new string[3]});
            Status.Text="セルを選んで Ctrl+V で貼り付け。列見出しをドラッグして移動。";
        }
        void NewColumn(){
            Program.Check(grid.ColumnCount<Tables.MaxCols,"100 列までです。");
            grid.Columns.Add(new DataGridViewTextBoxColumn{MinimumWidth=76,HeaderText=(grid.ColumnCount+1).ToString(),SortMode=DataGridViewColumnSortMode.Automatic});
        }
        void Populate(List<string[]> rows){
            grid.SuspendLayout();
            try{
                grid.Columns.Clear();
                int n=rows.Max(r=>r.Length);
                for(int j=0;j<n;j++)NewColumn();
                foreach(var r in rows)grid.Rows.Add(r.Cast<object>().ToArray());
            }finally{grid.ResumeLayout();}
            Status.Text=rows.Count+" 行 × "+grid.ColumnCount+" 列";
        }
        void Import(){
            using(var dlg=new OpenFileDialog{InitialDirectory=directory,Filter="CSV / TSV|*.csv;*.tsv;*.txt|すべて|*.*"}){
                if(dlg.ShowDialog(this)!=DialogResult.OK)return;
                Program.Check(new FileInfo(dlg.FileName).Length<=4*1024*1024,"ファイルが大きすぎます。");
                string raw=File.ReadAllText(dlg.FileName,Program.Utf8);
                Populate(Tables.Parse(raw,String.Equals(Path.GetExtension(dlg.FileName),".csv",StringComparison.OrdinalIgnoreCase)?',':'\t'));
            }
        }
        void Paste(){
            if(!Clipboard.ContainsText())return;
            string raw=Clipboard.GetText();
            var data=Tables.Parse(raw,raw.Contains("\t")?'\t':',');
            int x=grid.CurrentCell==null?0:grid.Columns[grid.CurrentCell.ColumnIndex].DisplayIndex;
            int y=grid.CurrentCell==null?0:grid.CurrentCell.RowIndex;
            int cols=x+data.Max(r=>r.Length);
            grid.EndEdit();
            if(x==0&&y==0&&grid.Rows.Cast<DataGridViewRow>().All(r=>r.Cells.Cast<DataGridViewCell>().All(c=>String.IsNullOrEmpty(Convert.ToString(c.Value))))){
                Populate(data);
                return;
            }
            Program.Check(cols<=Tables.MaxCols&&y+data.Count<=Tables.MaxRows&&Math.Max(cols,grid.ColumnCount)*Math.Max(y+data.Count,grid.RowCount-1)<=Tables.MaxCells,"表が大きすぎます。");
            while(cols>grid.ColumnCount)NewColumn();
            while(grid.NewRowIndex<y+data.Count)grid.Rows.Add();
            var order=Ordered();
            foreach(var row in data){
                for(int i=0;i<row.Length;i++)grid[order[x+i],y].Value=row[i];
                y++;
            }
        }
        int[] Ordered(){return grid.Columns.Cast<DataGridViewColumn>().OrderBy(c=>c.DisplayIndex).Select(c=>c.Index).ToArray();}
        List<string[]> Values(){
            grid.EndEdit();var order=Ordered();
            Program.Check(grid.RowCount-1<=Tables.MaxRows&&(grid.RowCount-1)*grid.ColumnCount<=Tables.MaxCells,"表が大きすぎます。");
            var rows=grid.Rows.Cast<DataGridViewRow>().Where(r=>!r.IsNewRow).Select(r=>order.Select(i=>Convert.ToString(r.Cells[i].Value)).ToArray()).ToList();
            while(rows.Count>0&&rows.Last().All(String.IsNullOrEmpty))rows.RemoveAt(rows.Count-1);
            Program.Check(rows.Count>0,"データを入力してください。");
            return rows;
        }
        string Code(){return Tables.Table(Values(),header.Checked);}
    }

    internal sealed class ImageForm:ToolForm {
        readonly string file,root;
        readonly PictureBox original=new PictureBox{Dock=DockStyle.Fill,SizeMode=PictureBoxSizeMode.Zoom,BackColor=Color.FromArgb(241,244,245)};
        readonly PictureBox preview=new PictureBox{Dock=DockStyle.Fill,SizeMode=PictureBoxSizeMode.Zoom,BackColor=Color.FromArgb(241,244,245)};
        readonly ComboBox format=new ComboBox{Width=78,DropDownStyle=ComboBoxStyle.DropDownList};
        readonly NumericUpDown width=new NumericUpDown{Minimum=1,Maximum=20000,Value=1600,Width=87};
        readonly NumericUpDown quality=new NumericUpDown{Minimum=1,Maximum=100,Value=86,Width=60};
        readonly System.Windows.Forms.Timer timer=new System.Windows.Forms.Timer{Interval=300};
        string path;
        byte[] data;
        bool loading;
        internal ImageForm(string file,string root):base("画像の最適化"){
            this.file=file;this.root=root;
            Add(TopBar,"画像を開く",Choose);
            format.Items.AddRange(new object[]{"PNG","JPEG"});format.SelectedIndex=0;
            TopBar.Controls.Add(Caption("形式"));TopBar.Controls.Add(format);
            TopBar.Controls.Add(Caption("幅 (px)"));TopBar.Controls.Add(width);
            TopBar.Controls.Add(Caption("JPEG 品質"));TopBar.Controls.Add(quality);
            quality.Enabled=false;
            var split=new SplitContainer{Dock=DockStyle.Fill,Width=800,SplitterDistance=400,SplitterWidth=8};
            split.Panel1.Controls.Add(original);split.Panel2.Controls.Add(preview);Body.Controls.Add(split);
            Add(Footer,"別名で保存して挿入",()=>Save(true),true);
            Add(Footer,"別名で保存",()=>Save(false));
            Status.Text="左に元画像、右に変換後の画像を表示します。";
            width.ValueChanged+=(o,e)=>Schedule();quality.ValueChanged+=(o,e)=>Schedule();
            format.SelectedIndexChanged+=(o,e)=>{quality.Enabled=format.SelectedIndex==1;Schedule();};
            timer.Tick+=(o,e)=>{timer.Stop();Safe(RenderPreview);};
            FormClosed+=(o,e)=>{timer.Dispose();Replace(original,null);Replace(preview,null);};
            Shown+=(o,e)=>Safe(Choose);
        }
        static void Replace(PictureBox box,Image next){
            Image old=box.Image;box.Image=next;if(old!=null)old.Dispose();
        }
        void Choose(){
            using(var dlg=new OpenFileDialog{InitialDirectory=Path.GetDirectoryName(file),Filter="画像|*.png;*.jpg;*.jpeg;*.bmp;*.tif;*.tiff"}){
                if(dlg.ShowDialog(this)!=DialogResult.OK)return;
                using(var src=Image.FromFile(dlg.FileName)){
                    Program.Check((long)src.Width*src.Height<=48000000,"画像が大きすぎます（上限 48 MP）。");
                    if(src.PropertyIdList.Contains(0x112)){
                        var value=src.GetPropertyItem(0x112).Value;
                        var rotate=new[]{0,0,4,2,6,5,1,7,3};
                        int orientation=BitConverter.ToUInt16(value,0);
                        if(orientation<rotate.Length)src.RotateFlip((RotateFlipType)rotate[orientation]);
                    }
                    Replace(original,new Bitmap(src));
                    loading=true;
                    path=dlg.FileName;
                    width.Maximum=src.Width;width.Value=Math.Min(1600,src.Width);
                    format.SelectedIndex=src.RawFormat.Guid==ImageFormat.Jpeg.Guid?1:0;
                    loading=false;
                }
                Schedule();
            }
        }
        void Schedule(){
            if(loading||original.Image==null)return;
            data=null;timer.Stop();timer.Start();
        }
        internal static byte[] Encode(Image src,int w,bool jpg,long q){
            int h=Math.Max(1,(int)Math.Round(src.Height*(double)w/src.Width));
            using(var dest=new Bitmap(w,h,PixelFormat.Format32bppArgb))
            using(var memory=new MemoryStream()){
                using(var g=Graphics.FromImage(dest)){
                    g.Clear(jpg?Color.White:Color.Transparent);
                    g.InterpolationMode=System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                    g.PixelOffsetMode=System.Drawing.Drawing2D.PixelOffsetMode.HighQuality;
                    using(var attr=new ImageAttributes()){
                        attr.SetWrapMode(System.Drawing.Drawing2D.WrapMode.TileFlipXY);
                        g.DrawImage(src,new Rectangle(0,0,w,h),0,0,src.Width,src.Height,GraphicsUnit.Pixel,attr);
                    }
                }
                if(jpg){
                    using(var args=new EncoderParameters(1)){
                        args.Param[0]=new EncoderParameter(System.Drawing.Imaging.Encoder.Quality,q);
                        dest.Save(memory,ImageCodecInfo.GetImageEncoders().First(c=>c.FormatID==ImageFormat.Jpeg.Guid),args);
                    }
                }else dest.Save(memory,ImageFormat.Png);
                return memory.ToArray();
            }
        }
        void RenderPreview(){
            timer.Stop();if(original.Image==null)return;
            var src=original.Image;
            byte[] bytes=Encode(src,(int)width.Value,format.SelectedIndex==1,(long)quality.Value);
            using(var memory=new MemoryStream(bytes))
            using(var img=Image.FromStream(memory))Replace(preview,new Bitmap(img));
            data=bytes;
            Status.Text=String.Format("{0} × {1}  {2:N1} KB   →   {3} × {4}  {5:N1} KB{6}",src.Width,src.Height,
                new FileInfo(path).Length/1024.0,preview.Image.Width,preview.Image.Height,data.Length/1024.0,format.SelectedIndex==1?"   JPEG の背景は白":"");
        }
        void Save(bool insert){
            if(data==null)RenderPreview();
            Program.Check(data!=null,"画像を選択してください。");
            string ext=format.SelectedIndex==1?"jpg":"png";
            using(var dlg=new SaveFileDialog{InitialDirectory=Path.GetDirectoryName(file),FileName=Path.GetFileNameWithoutExtension(path)+"-small."+ext,
                Filter=ext.ToUpperInvariant()+"|*."+ext,DefaultExt=ext}){
                if(dlg.ShowDialog(this)!=DialogResult.OK)return;
                var output=Program.LocalPath(dlg.FileName);
                Program.Check(!File.Exists(output)&&Path.GetExtension(output).Equals("."+ext,StringComparison.OrdinalIgnoreCase),"新しいファイル名と正しい拡張子を指定してください。");
                string relative=null;
                if(insert){
                    Program.CheckPath(root,output);
                    relative=Uri.UnescapeDataString(new Uri(file).MakeRelativeUri(new Uri(output)).ToString());
                }
                using(var stream=new FileStream(output,FileMode.CreateNew,FileAccess.Write))stream.Write(data,0,data.Length);
                if(insert)Done("#image("+Program.Literal(relative)+", width: 100%)");
                else Status.Text="保存先　"+output;
            }
        }
    }

    internal sealed class OutlineForm:ToolForm {
        readonly ListBox list=new ListBox{Dock=DockStyle.Fill,BorderStyle=BorderStyle.FixedSingle,HorizontalScrollbar=true,IntegralHeight=false};
        readonly TextBox filter=new TextBox{Width=320};
        readonly List<Heading> items;
        public OutlineForm(string file,string root):base("原稿の見出し"){
            items=new Manuscript(file,root,false).Headings;
            TopBar.Controls.Add(Caption("検索"));TopBar.Controls.Add(filter);Body.Controls.Add(list);
            Add(Footer,"見出しへ移動",Go,true);
            filter.TextChanged+=(o,e)=>Filter();
            filter.KeyDown+=(o,e)=>{if(e.KeyCode==Keys.Enter){e.SuppressKeyPress=true;Safe(Go);}};
            list.DoubleClick+=(o,e)=>Safe(Go);
            list.KeyDown+=(o,e)=>{if(e.KeyCode==Keys.Enter)Safe(Go);};
            Filter();Shown+=(o,e)=>filter.Focus();
        }
        void Filter(){
            list.BeginUpdate();list.Items.Clear();
            foreach(var item in items)if(item.ToString().IndexOf(filter.Text,StringComparison.OrdinalIgnoreCase)>=0)list.Items.Add(item);
            list.EndUpdate();
            if(list.Items.Count>0)list.SelectedIndex=0;
            Status.Text="保存済みの原稿　"+list.Items.Count+" 件";
        }
        void Go(){
            var item=list.SelectedItem as Heading;
            if(item!=null)Done(new JavaScriptSerializer().Serialize(new object[]{item.FileName,item.Line}));
        }
    }
}
