// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;

namespace TypstTools {
    internal sealed class Heading {
        internal string FileName,Label;
        internal int Line;
        public override string ToString(){return Label+"     ·     "+Path.GetFileName(FileName)+"  "+(Line+1);}
    }
    internal sealed class Manuscript {
        readonly Dictionary<string,string> sources=new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
        readonly HashSet<string> assets=new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        internal readonly List<Heading> Headings=new List<Heading>();
        readonly StringBuilder stamp=new StringBuilder("zt-pdf-2");
        readonly Dictionary<string,int> references=new Dictionary<string,int>(StringComparer.OrdinalIgnoreCase);
        readonly Dictionary<string,int> placeholders=new Dictionary<string,int>(StringComparer.OrdinalIgnoreCase);
        readonly string root;
        long sourceSize;
        bool safeCache=true;
        static readonly Regex HeadingLine=new Regex(@"^\s*(=+)\s+(.+?)\s*$");
        static readonly Regex Include=new Regex(@"(?:^|[#;{(\s])(?:include|import)\s*$");
        static readonly Regex Dependency=new Regex(@"(?:include|import)\s+(?![\s""])|\b(?:read|csv|json|yaml|xml|bibliography|image)\s*\(\s*(?![\s""])|\b(?:datetime\.today|sys\.inputs)\b");
        static readonly Regex Dimensions=new Regex(@"(?:^|,)\s*(width|height)\s*:\s*(\d+(?:\.\d+)?)(%|pt|mm|cm|in|em)\s*(?=,|\))");
        static readonly Regex Figure=new Regex(@"\G(?<![\w.-])(?<kind>image|cetz\.canvas|fletcher\.diagram|canvas|diagram)\s*\(");
        static string Parent(string path){return Path.GetDirectoryName(path);}
        internal Manuscript(string file,string root,bool draft){
            this.root=root;
            Scan(file,0);
        }
        internal string SourceIndex(){
            return new JavaScriptSerializer().Serialize(new object[]{Program.Hash(stamp.ToString()),sources.Keys.ToArray()});
        }
        internal static string EditablePdf(string file,string root,bool force){
            var before=Program.Hash(new Manuscript(file,root,false).stamp.ToString());
            var pdf=Compile(file,root,false,force);
            Program.Check(before==Program.Hash(new Manuscript(file,root,false).stamp.ToString()),
                "コンパイル中に原稿が変わりました。再読み込みしてください。");
            return new JavaScriptSerializer().Serialize(new object[]{pdf,before});
        }
        // Ignore quoted strings, comments and raw examples when walking delimiters.
        static int Skip(string text,int i){
            char c=text[i];
            if(c=='"'){
                for(int j=i+1;j<text.Length;j++){
                    if(text[j]=='\\')j++;
                    else if(text[j]=='"')return j+1;
                }
                return text.Length;
            }
            if(c=='\u0060'){
                int j=i+1;while(j<text.Length&&text[j]==c)j++;
                int at=text.IndexOf(text.Substring(i,j-i),j,StringComparison.Ordinal);
                return at<0?text.Length:at+j-i;
            }
            if(c=='/'&&i+1<text.Length){
                if(text[i+1]=='/'){
                    int at=text.IndexOf('\n',i+2);return at<0?text.Length:at;
                }
                if(text[i+1]=='*'){
                    int depth=1;
                    for(int j=i+2;j+1<text.Length;j++){
                        if(text[j]=='/'&&text[j+1]=='*'){depth++;j++;}
                        else if(text[j]=='*'&&text[j+1]=='/'){if(--depth==0)return j+2;j++;}
                    }
                    return text.Length;
                }
            }
            return i;
        }
        string Resolve(string file,string literal){
            if(String.IsNullOrWhiteSpace(literal)||literal.Length>1000||literal.StartsWith("@")||
                literal.IndexOfAny(new[]{'\\',':','?','*','<','>','|','"','\n','\r','\0'})>=0||literal.StartsWith("//"))return null;
            string path;
            try{
                path=Path.GetFullPath(Path.Combine(literal.StartsWith("/")?root:Parent(file),literal.TrimStart('/').Replace('/','\\')));
                if(!Program.Inside(root,path)||!File.Exists(path))return null;
                Program.CheckPath(root,path);
            }catch(Exception){return null;}
            return path;
        }
        void Scan(string file,int depth){
            if(sources.ContainsKey(file))return;
            Program.Check(depth<96&&sources.Count<1500,"参照ファイルが多すぎます。");
            Program.CheckPath(root,file);
            sourceSize+=new FileInfo(file).Length;
            Program.Check(sourceSize<32*1024*1024,"原稿の合計サイズが 32 MiB を超えています。");
            string raw=File.ReadAllText(file,Program.Utf8);
            sources.Add(file,raw);
            stamp.Append('\n').Append(file).Append(':').Append(Program.Hash(raw));
            if(Dependency.IsMatch(raw))safeCache=false;
            int row=0,start=0;
            for(int i=0;i<raw.Length;){
                if(i==start){
                    int end=raw.IndexOf('\n',i);if(end<0)end=raw.Length;
                    var h=HeadingLine.Match(raw.Substring(i,end-i));
                    if(h.Success&&Headings.Count<20000)Headings.Add(new Heading{FileName=file,Line=row,
                        Label=new string(' ',Math.Min(36,(h.Groups[1].Length-1)*4))+h.Groups[2].Value});
                }
                int next=Skip(raw,i);
                if(next>i&&raw[i]=='"'&&next-i>=2){
                    string literal=raw.Substring(i+1,next-i-2);
                    bool module=Include.IsMatch(raw.Substring(Math.Max(start,i-50),i-Math.Max(start,i-50)));
                    string before=raw.Substring(Math.Max(0,i-96),Math.Min(i,96));
                    bool input=Regex.IsMatch(before,@"\b(?:read|image|csv|json|yaml|toml|xml|bibliography|cbor)\s*\(\s*$");
                    string path=module||input||Regex.IsMatch(literal,@"\.(?:typ|bib|yml|yaml|csl|png|svg|gif|jpe?g|webp|pdf|bmp|csv|tsv|json|toml|xml|cbor)$",RegexOptions.IgnoreCase) ? Resolve(file,literal) : null;
                    if(path!=null)Increment(references,path);
                    if(path!=null&&module&&String.Equals(Path.GetExtension(path),".typ",StringComparison.OrdinalIgnoreCase)){
                        Scan(path,depth+1);
                    }else if(path!=null&&assets.Add(path)){
                        var info=new FileInfo(path);
                        stamp.Append('\n').Append(path).Append(':').Append(info.Length).Append(':').Append(info.LastWriteTimeUtc.Ticks);
                    }else if(module&&path==null&&!literal.StartsWith("@"))safeCache=false;
                }
                if(next==i)next++;
                for(;i<next;i++)if(raw[i]=='\n'){row++;start=i+1;}
            }
        }

        static void Increment(Dictionary<string,int> counts,string key){
            int count;
            counts.TryGetValue(key,out count);
            counts[key]=count+1;
        }
        static int Big16(BinaryReader b){return b.ReadByte()*256+b.ReadByte();}
        static int Big32(BinaryReader b){return Big16(b)*65536+Big16(b);}
        // Inspect only the header. A draft should not decode a full camera image.
        internal static double Aspect(string path){
            try{
                using(var stream=File.OpenRead(path))
                using(var b=new BinaryReader(stream)){
                    int magic=Big16(b),w=0,h=0;
                    if(magic==0x8950){
                        stream.Position=16;w=Big32(b);h=Big32(b);
                    }else if(magic==0x4749){
                        stream.Position=6;w=b.ReadUInt16();h=b.ReadUInt16();
                    }else if(magic==0x424d){
                        stream.Position=18;w=b.ReadInt32();h=b.ReadInt32();
                    }else if(magic==0xffd8){
                        while(stream.Position<Math.Min(stream.Length,1024*1024)){
                            if(b.ReadByte()!=255)break;
                            int tag;
                            do{tag=b.ReadByte();}while(tag==255&&stream.Position<1024*1024);
                            if(tag==0xda||tag==0xd9)break;
                            int length=Big16(b);
                            if(length<2)break;
                            if(tag>=0xc0&&tag<=0xcf&&tag!=0xc4&&tag!=0xc8&&tag!=0xcc){
                                b.ReadByte();h=Big16(b);w=Big16(b);break;
                            }
                            stream.Position+=length-2;
                        }
                    }
                    return w>0&&h>0&&(double)h/w<100?(double)h/w:0;
                }
            }catch(IOException){return 0;}catch(UnauthorizedAccessException){return 0;}
        }

        static int EndOfCall(string text,int open){
            int level=1;
            for(int i=open+1;i<text.Length;i++){
                int last=Skip(text,i);if(last>i){i=last-1;continue;}
                if(text[i]=='(')level++;
                else if(text[i]==')'&&--level==0)return i+1;
            }
            return -1;
        }
        internal string Rewrite(string file,string raw){
            var result=new StringBuilder();
            bool cetz=raw.Contains("@preview/cetz:"),fletcher=raw.Contains("@preview/fletcher:");
            int copied=0;
            for(int i=0;i<raw.Length;){
                int skip=Skip(raw,i);
                if(skip>i){i=skip;continue;}
                char c=raw[i];
                if(c!='i'&&c!='c'&&c!='d'&&c!='f'){i++;continue;}
                var m=Figure.Match(raw,i);
                if(!m.Success){i++;continue;}
                if(m.Index!=i){i++;continue;}
                string kind=m.Groups["kind"].Value;
                int open=i+m.Length-1;
                int prev=i-1;
                while(prev>=0&&Char.IsWhiteSpace(raw[prev]))prev--;
                if(prev<0||"#(,:={".IndexOf(raw[prev])<0||(kind=="canvas"&&!cetz)||(kind=="diagram"&&!fletcher)){
                    i=open+1;continue;
                }
                int end=EndOfCall(raw,open);
                if(end<0)break;
                string call=raw.Substring(open+1,end-open-1).TrimStart();
                string asset=null;
                if(kind=="image"){
                    if(!call.StartsWith("\"")){i=end;continue;}
                    int last=Skip(call,0);
                    if(last<2||(asset=Resolve(file,call.Substring(1,last-2)))==null){i=end;continue;}
                }
                string width=null,height=null;
                foreach(Match dim in Dimensions.Matches(call)){
                    string length=dim.Groups[2].Value+dim.Groups[3].Value;
                    if(dim.Groups[1].Value=="width")width=length;else height=length;
                }
                if(asset!=null&&height==null&&width!=null&&Regex.IsMatch(asset,@"\.(png|jpe?g|bmp|gif)$",RegexOptions.IgnoreCase)){
                    double aspect=Aspect(asset);
                    if(aspect>0){
                        string ratio=aspect.ToString("0.########",CultureInfo.InvariantCulture);
                        height=width.EndsWith("%")?"size.width * "+width+" * "+ratio:width+" * "+ratio;
                    }
                }
                if(asset!=null)Increment(placeholders,asset);
                string label=asset==null?kind:Path.GetFileName(asset);
                string placeholder="block(width: "+(width??"100%")+", height: "+(height??"30mm")+
                    ", fill: rgb(\"#e4eeec\"), clip: true, align(center + horizon, text(size: 8pt, fill: rgb(\"#295850\"), "+Program.Literal(label)+")))";
                if(height!=null&&height.StartsWith("size."))placeholder="layout(size => "+placeholder+")";
                result.Append(raw,copied,i-copied).Append(placeholder);
                copied=end;i=end;
            }
            return result.Append(raw,copied,raw.Length-copied).ToString();
        }

        static void Cleanup(string directory){
            var info=new DirectoryInfo(directory);
            var entries=info.GetFiles().Where(f=>Regex.IsMatch(f.Name,@"^[a-f0-9]{64}-[a-f0-9]{32}(?:\.pdf|-\d+\.png)$"))
                .OrderByDescending(f=>f.LastWriteTimeUtc).ToList();
            long used=0;
            foreach(var f in entries){
                used+=f.Length;
                if(used<=256L*1024*1024&&f.LastWriteTimeUtc>DateTime.UtcNow.AddDays(-14))continue;
                if(f.LastWriteTimeUtc>DateTime.UtcNow.AddMinutes(-15))continue;
                try{f.Delete();}catch(IOException){}catch(UnauthorizedAccessException){}
            }
        }
        string Mirror(string source,string directory){
            string path=Path.GetFullPath(Path.Combine(directory,source.Substring(Program.Prefix(root).Length)));
            Program.CheckPath(directory,path);
            Directory.CreateDirectory(Parent(path));
            return path;
        }
        void WriteDraft(string directory){
            placeholders.Clear();
            foreach(var entry in sources){
                var text=Rewrite(entry.Key,entry.Value);
                File.WriteAllText(Mirror(entry.Key,directory),text,Program.Utf8);
            }
            long size=0;
            foreach(var path in assets){
                if(sources.ContainsKey(path)||(placeholders.ContainsKey(path)&&placeholders[path]>=references[path]))continue;
                size+=new FileInfo(path).Length;
                Program.Check(size<=512L*1024*1024,"下書きの補助ファイルが多すぎます。PDF 表示に切り替えてください。");
                File.Copy(path,Mirror(path,directory));
            }
        }
        static string Rendered(string output,int page){
            if(page==0)return output;
            int total=Int32.Parse(Path.GetFileNameWithoutExtension(output).Split('-').Last(),CultureInfo.InvariantCulture);
            Program.Check(total>=page,"ページ番号が不正です。");
            return new JavaScriptSerializer().Serialize(new object[]{output,page,total});
        }
        internal static string Compile(string file,string root,bool draft,bool force,int page=0){
            var doc=new Manuscript(file,root,draft);
            string runtime=Path.GetFullPath(Path.Combine(AppDomain.CurrentDomain.BaseDirectory,@"..\runtime\tinymist.exe"));
            Program.Check(File.Exists(runtime),"同梱の Tinymist が見つかりません。");
            string version=new FileInfo(runtime).LastWriteTimeUtc.Ticks.ToString();
            string prefix=Program.Hash(root+"\n"+file+"\n"+version+"\n"+draft+"\n"+page+"\n"+doc.stamp)+"-";
            string store=Directory.CreateDirectory(Program.Cache).FullName;
            try{Cleanup(store);}catch(IOException){}catch(UnauthorizedAccessException){}
            if(!force&&doc.safeCache){
                var cached=new DirectoryInfo(store).GetFiles(prefix+(page>0?"*.png":"*.pdf")).Where(f=>f.Length>0)
                    .OrderByDescending(f=>f.LastWriteTimeUtc).FirstOrDefault();
                if(cached!=null)return Rendered(cached.FullName,page);
            }
            string nonce=Guid.NewGuid().ToString("N");
            string work=Path.Combine(store,"draft-"+nonce),part=Path.Combine(store,"pending-"+nonce+(page>0?"-{p}-{t}.png":".pdf"));
            string output=Path.Combine(store,prefix+nonce+".pdf");
            try{
                if(draft){
                    Directory.CreateDirectory(work);
                    doc.WriteDraft(work);
                    root=work;file=doc.Mirror(file,work);
                }
                string pages=page>0?"--ppi 132 --pages "+page+" ":"";
                var cmd=new ProcessStartInfo(runtime,"compile "+pages+"--root "+Program.QuoteArg(root)+" "+Program.QuoteArg(file)+" "+Program.QuoteArg(part)){
                    WorkingDirectory=Path.GetDirectoryName(runtime),UseShellExecute=false,CreateNoWindow=true,
                    RedirectStandardError=true,RedirectStandardOutput=true,StandardErrorEncoding=Encoding.UTF8};
                using(var child=Process.Start(cmd)){
                    var stdout=child.StandardOutput.ReadToEndAsync();
                    var error=child.StandardError.ReadToEndAsync();
                    if(!child.WaitForExit(120000)){
                        child.Kill();throw new TimeoutException("PDF の生成がタイムアウトしました。");
                    }
                    stdout.GetAwaiter().GetResult();
                    string message=error.GetAwaiter().GetResult().Replace(work,doc.root).Trim();
                    if(page>0&&child.ExitCode==0){
                        string path=Directory.GetFiles(store,"pending-"+nonce+"-*.png").SingleOrDefault();
                        if(path==null&&page>1)return Compile(file,root,false,force,1);
                        Program.Check(path!=null,"ページを描画できませんでした。");
                        part=path;
                        output=Path.Combine(store,prefix+nonce+"-"+Path.GetFileName(path).Split('-').Last());
                    }
                    Program.Check(child.ExitCode==0&&File.Exists(part)&&new FileInfo(part).Length>0,
                        message.Length==0?"PDF の生成に失敗しました。":message.Substring(0,Math.Min(2048,message.Length)));
                }
                File.Move(part,output);
                return Rendered(output,page);
            }finally{
                if(File.Exists(part))File.Delete(part);
                if(draft&&Directory.Exists(work)){
                    try{Directory.Delete(work,true);}catch(IOException){}catch(UnauthorizedAccessException){}
                }
            }
        }
    }
}
