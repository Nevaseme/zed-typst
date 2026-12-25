// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Drawing;
using System.Windows.Forms;
namespace TypstTools {
    internal static class Tests {
        static void Assert(bool ok,string message){if(!ok)throw new Exception(message);}
        internal static void Run(string dir){
            var root=Directory.CreateDirectory(Path.Combine(dir,"論文 テスト")).FullName;
            var chapter=Path.Combine(root,"章 1.typ");
            var file=Path.Combine(root,"main.typ");
            var image=Path.Combine(root,"sample.png");
            var rows=Tables.Parse("題名,値,\r\n\"#panic(\\) [x], 1\",\"a\"\"b\nc\",100\r\n",',');
            Assert(rows.Count==2&&rows[0].Length==3&&rows[1][1]=="a\"b\nc","Quoted CSV");
            Assert(Tables.Parse("a\t\tc\n日本語\t2\t3",'\t')[0][1]=="","TSV");
            bool invalid=false;try{Tables.Parse("\"bad",',');}catch(InvalidDataException){invalid=true;}
            Assert(invalid,"Malformed CSV");
            string table=Tables.Table(rows,true);
            using(var bitmap=new Bitmap(1600,800)){
                using(var g=Graphics.FromImage(bitmap)){g.Clear(Color.Teal);}
                bitmap.Save(image,System.Drawing.Imaging.ImageFormat.Png);
                foreach(bool jpeg in new[]{true,false}){
                    byte[] data=ImageForm.Encode(bitmap,320,jpeg,80);
                    var copy=Path.Combine(root,jpeg?"photo.jpg":"photo.png");
                    File.WriteAllBytes(copy,data);
                    Assert(Manuscript.Aspect(copy)==0.5,"Header dimensions");
                    using(var stream=new MemoryStream(data))
                    using(var scaled=Image.FromStream(stream))Assert(scaled.Width==320&&scaled.Height==160,"Image scaling");
                }
            }
            string main="= Main\n#include \"章 1.typ\"\n";
            string source="== 試料 🧪\nScientific figure\n#image(\"sample.png\", width: 60%)\n"+table+"\n#pagebreak()\nSecond page\n";
            File.WriteAllText(file,main,Program.Utf8);
            File.WriteAllText(chapter,source,Program.Utf8);
            var doc=new Manuscript(file,root,true);
            Assert(doc.Headings.Count==2&&doc.Headings[1].FileName==chapter&&doc.Headings[1].Line==0,"Included chapter");
            var placeholder=doc.Rewrite(chapter,source);
            Assert(placeholder.Contains("size.width")&&!placeholder.Contains("#image("),"Image placeholder");
            string literal="// #image(\"sample.png\")\n#let v=\"image(x)\"\n";
            Assert(doc.Rewrite(chapter,literal)==literal,"Literal text");
            var diagram=doc.Rewrite(chapter,"#cetz.canvas({let p=(1,2)})\n#fletcher.diagram(node((0,0)))");
            Assert(!diagram.Contains("node(")&&!diagram.Contains("let p="),"Figure placeholders");
            var pdf=Manuscript.Compile(file,root,false,false);
            Assert(File.Exists(pdf)&&File.ReadAllBytes(pdf).Take(4).SequenceEqual(new byte[]{37,80,68,70}),"PDF");
            Assert(Manuscript.Compile(file,root,false,false)==pdf,"Cache miss");
            var exported=Path.Combine(root,"export.pdf");
            Program.ExportPdf(pdf,exported);
            Program.ExportPdf(pdf,exported);
            Assert(File.ReadAllBytes(pdf).SequenceEqual(File.ReadAllBytes(exported)),"PDF export");
            try{Program.ExportPdf(pdf,file);throw new Exception("Allowed overwrite of source");}catch(InvalidDataException){}
            var serializer=new System.Web.Script.Serialization.JavaScriptSerializer();
            var edit=serializer.Deserialize<string[]>(Manuscript.EditablePdf(file,root,false));
            var saved=new Manuscript(file,root,false).SourceIndex();
            Assert(edit[0]==pdf && saved.Contains(edit[1]) && saved.Contains(Path.GetFileName(chapter)),"Editable PDF source index");
            var page=Manuscript.Compile(file,root,false,false,2);
            var png=new System.Web.Script.Serialization.JavaScriptSerializer().Deserialize<object[]>(page);
            Assert((int)png[1]==2&&(int)png[2]==2&&File.Exists((string)png[0]),"Paged preview");
            using(var raster=Image.FromFile((string)png[0]))Assert(raster.Height>raster.Width,"Raster size");
            Assert(Manuscript.Compile(file,root,false,false,2)==page,"Page cache");
            Assert(Manuscript.Compile(file,root,false,false,1)!=page,"Different pages");
            var fallback=Manuscript.Compile(file,root,false,false,9);
            Assert(fallback.EndsWith(",1,2]"),"Deleted page fallback");
            var draft=Manuscript.Compile(file,root,true,false);
            Assert(File.Exists(draft)&&draft!=pdf,"Draft output");
            Assert(!Directory.GetDirectories(Program.Cache,"draft-*").Any(),"Draft cleanup");
            Assert(File.ReadAllText(file)==main&&File.ReadAllText(chapter)==source,"Original changed");
            File.AppendAllText(chapter,"\nChanged\n");
            Assert(!new Manuscript(file,root,false).SourceIndex().Contains(edit[1]),"Stale editable PDF");
            Assert(Manuscript.Compile(file,root,false,false)!=pdf,"Stale chapter");
            File.AppendAllText(chapter,"\n#panic(\"invalid\")\n");
            bool failed=false;try{Manuscript.Compile(file,root,false,false);}catch(InvalidDataException){failed=true;}
            Assert(failed&&File.Exists(pdf),"Retain last successful PDF");
            using(var grid=new TableForm(root))using(var outline=new OutlineForm(file,root))using(var photo=new ImageForm(file,root)){
                Assert(grid.Controls.Count>0&&photo.Controls.Count>0&&outline.Controls.Count>0,"UI");
            }
            Console.WriteLine("PASS tables, escaping, PNG/JPEG scaling, outline, PDF, draft, cache, error retention");
        }
    }
}
