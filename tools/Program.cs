// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Windows.Forms;

namespace TypstTools {
    static class Program {
        internal static readonly UTF8Encoding Utf8=new UTF8Encoding(false,true);
        internal static string Cache {
            get {
#if TEST
                return Path.Combine(Environment.GetEnvironmentVariable("ZTM_TEST_ROOT"),"pdf-cache");
#else
                return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"ZedTypst","pdf-cache");
#endif
            }
        }

        internal static void Check(bool ok,string message){
            if(!ok)throw new InvalidDataException(message);
        }
        internal static string Hash(string value){
            using(var sha=SHA256.Create())
                return BitConverter.ToString(sha.ComputeHash(Utf8.GetBytes(value))).Replace("-","").ToLowerInvariant();
        }
        internal static string Literal(string value){
            var s=new StringBuilder("\"");
            foreach(char c in value){
                switch(c){
                    case '\\':s.Append("\\\\");break;
                    case '"':s.Append("\\\"");break;
                    case '\n':s.Append("\\n");break;
                    case '\r':s.Append("\\r");break;
                    case '\t':s.Append("\\t");break;
                    default:if(Char.IsControl(c))s.Append("\\u{"+((int)c).ToString("x")+"}");else s.Append(c);break;
                }
            }
            return s.Append('"').ToString();
        }
        internal static string QuoteArg(string value){
            Check(!value.Contains("\""),"Invalid path");
            return "\""+value+(value.EndsWith("\\")?"\\":"")+"\"";
        }
        internal static string LocalPath(string value){
            if(value.StartsWith(@"\\?\") && value.Length>6 && value[5]==':')value=value.Substring(4);
            Check(!value.StartsWith(@"\\")&&Path.IsPathRooted(value),"ローカルのファイルを選んでください。");
            return Path.GetFullPath(value);
        }
        internal static string Prefix(string path){
            return Path.GetFullPath(path).TrimEnd('\\')+"\\";
        }
        internal static bool Inside(string root,string path){
            return path.StartsWith(Prefix(root),StringComparison.OrdinalIgnoreCase);
        }
        internal static void CheckPath(string root,string path){
            Check(Inside(root,path),"プロジェクト外のパスです。");
            var boundary=Prefix(root);
            for(var item=path;item!=null&&item.Length>=boundary.Length;item=Path.GetDirectoryName(item)){
                if(File.Exists(item)||Directory.Exists(item))
                    Check((File.GetAttributes(item)&FileAttributes.ReparsePoint)==0,"リンク先のファイルは扱えません。");
            }
        }

        internal static void ExportPdf(string pdf,string destination){
            Check(String.Equals(Path.GetExtension(destination),".pdf",StringComparison.OrdinalIgnoreCase),
                "拡張子は .pdf にしてください。");
            string pending=Path.Combine(Path.GetDirectoryName(destination),".zed-typst-"+Guid.NewGuid().ToString("N")+".tmp");
            try{
                File.Copy(pdf,pending,false);
                if(File.Exists(destination))File.Replace(pending,destination,null);
                else File.Move(pending,destination);
            }finally{if(File.Exists(pending))File.Delete(pending);}
        }
        [STAThread]
        static int Main(string[] args){
            bool interactive=false;
            try{
#if TEST
                if(args.Length==2 && args[0]=="test"){Tests.Run(args[1]);return 0;}
#endif
                Check(args.Length==4,"Open from the Zed Typst preview.");
                if(args[0]=="pdf-frame"||args[0]=="pdf-search"){
                    NativePdf.Run(args[1],Int32.Parse(args[2]),Int32.Parse(args[3]),args[0]=="pdf-search");return 0;
                }
                string mode=args[0],file=LocalPath(args[1]),root=LocalPath(args[2]);
                CheckPath(root,file);
                Check(String.Equals(Path.GetExtension(file),".typ",StringComparison.OrdinalIgnoreCase),"Typst source required");
                string result;
                int page;
                if(mode.StartsWith("page-",StringComparison.Ordinal)&&Int32.TryParse(mode.Substring(5),out page)&&page>0){
                    result=Manuscript.Compile(file,root,false,args[3]=="refresh",page);
                }else if(mode=="pdf"||mode=="draft"){
                    result=Manuscript.Compile(file,root,mode=="draft",args[3]=="refresh");
                }else if(mode=="edit-pdf"){
                    result=Manuscript.EditablePdf(file,root,args[3]=="refresh");
                }else if(mode=="pdf-sources"){
                    result=new Manuscript(file,root,false).SourceIndex();
                }else{
                    interactive=true;
                    Application.EnableVisualStyles();
                    Application.SetCompatibleTextRenderingDefault(false);
                    if(mode=="export-pdf"){
                        using(var dialog=new SaveFileDialog{
                            Title="保存済みの原稿から PDF を書き出す",Filter="PDF (*.pdf)|*.pdf",
                            InitialDirectory=Path.GetDirectoryName(file),FileName=Path.GetFileNameWithoutExtension(file)+".pdf",
                            AddExtension=true,DefaultExt="pdf",OverwritePrompt=true,RestoreDirectory=true}){
                            if(dialog.ShowDialog()!=DialogResult.OK)return 0;
                            var outputFile=LocalPath(dialog.FileName);
                            var pdf=Manuscript.Compile(file,root,false,false);
                            ExportPdf(pdf,outputFile);
                        }
                        return 0;
                    }
                    ToolForm form;
                    if(mode=="table")form=new TableForm(Path.GetDirectoryName(file));
                    else if(mode=="image")form=new ImageForm(file,root);
                    else if(mode=="outline")form=new OutlineForm(file,root);
                    else throw new ArgumentException("Unknown tool");
                    using(form){if(form.ShowDialog()!=DialogResult.OK)return 0;result=form.Result;}
                }
                using(var output=new StreamWriter(Console.OpenStandardOutput(),Utf8))output.Write(result);
                return 0;
            }catch(Exception ex){
                var message=ex.GetBaseException().Message;
                if(interactive)MessageBox.Show(message,"Zed Typst",MessageBoxButtons.OK,MessageBoxIcon.Warning);
                using(var error=new StreamWriter(Console.OpenStandardError(),Utf8))error.Write(message);
                return 1;
            }
        }
    }
}
