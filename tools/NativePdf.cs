// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Web.Script.Serialization;

namespace TypstTools {
    // PDFium runs in this short-lived helper. No scripting, external file
    // callbacks, forms, shell launches or PDF actions are enabled.
    internal static class NativePdf {
        const string Dll="pdfium.dll";
        [DllImport(Dll)] static extern void FPDF_InitLibrary();
        [DllImport(Dll)] static extern void FPDF_DestroyLibrary();
        [DllImport(Dll)] static extern IntPtr FPDF_LoadMemDocument64(IntPtr data,UIntPtr size,IntPtr password);
        [DllImport(Dll)] static extern void FPDF_CloseDocument(IntPtr doc);
        [DllImport(Dll)] static extern int FPDF_GetPageCount(IntPtr doc);
        [DllImport(Dll)] static extern IntPtr FPDF_LoadPage(IntPtr doc,int index);
        [DllImport(Dll)] static extern void FPDF_ClosePage(IntPtr pg);
        [DllImport(Dll)] static extern float FPDF_GetPageWidthF(IntPtr pg);
        [DllImport(Dll)] static extern float FPDF_GetPageHeightF(IntPtr pg);
        [DllImport(Dll)] static extern IntPtr FPDFBitmap_CreateEx(int w,int h,int format,IntPtr data,int stride);
        [DllImport(Dll)] static extern void FPDFBitmap_Destroy(IntPtr bitmap);
        [DllImport(Dll)] static extern void FPDF_RenderPageBitmap(IntPtr bitmap,IntPtr pg,int x,int y,int w,int h,int rotate,int flags);
        [DllImport(Dll)] static extern IntPtr FPDFText_LoadPage(IntPtr page);
        [DllImport(Dll)] static extern void FPDFText_ClosePage(IntPtr text);
        [DllImport(Dll)] static extern int FPDFText_CountChars(IntPtr text);
        [DllImport(Dll)] static extern uint FPDFText_GetUnicode(IntPtr text,int i);
        [DllImport(Dll)] static extern int FPDFText_GetCharBox(IntPtr text,int i,out double l,out double r,out double b,out double t);
        [DllImport(Dll)] static extern int FPDFLink_Enumerate(IntPtr page,ref int position,out IntPtr link);
        [StructLayout(LayoutKind.Sequential)] struct Rect {public float left,top,right,bottom;}
        [DllImport(Dll)] static extern int FPDFLink_GetAnnotRect(IntPtr link,out Rect rect);
        [DllImport(Dll)] static extern IntPtr FPDFLink_GetAction(IntPtr link);
        [DllImport(Dll)] static extern IntPtr FPDFLink_GetDest(IntPtr doc,IntPtr link);
        [DllImport(Dll)] static extern IntPtr FPDFAction_GetDest(IntPtr doc,IntPtr action);
        [DllImport(Dll)] static extern uint FPDFAction_GetType(IntPtr action);
        [DllImport(Dll)] static extern uint FPDFAction_GetURIPath(IntPtr doc,IntPtr action,byte[] data,uint len);
        [DllImport(Dll)] static extern int FPDFDest_GetDestPageIndex(IntPtr doc,IntPtr dest);
        static void Require(bool ok){Program.Check(ok,"Cannot read this PDF page.");}
        static List<object> Links(IntPtr doc,IntPtr pg,float h){
            var list=new List<object>();
            int pos=0;
            IntPtr link;
            while(list.Count<4096&&FPDFLink_Enumerate(pg,ref pos,out link)!=0){
                Rect rect;
                if(FPDFLink_GetAnnotRect(link,out rect)==0)continue;
                var action=FPDFLink_GetAction(link);
                var dest=FPDFLink_GetDest(doc,link);
                string target=null;
                if(action!=IntPtr.Zero){
                    uint kind=FPDFAction_GetType(action);
                    if(kind==1)dest=FPDFAction_GetDest(doc,action);
                    if(kind==3){
                        var bytes=new byte[4096];
                        uint len=FPDFAction_GetURIPath(doc,action,bytes,(uint)bytes.Length);
                        if(len>1&&len<=bytes.Length)target=Encoding.UTF8.GetString(bytes,0,(int)len-1);
                    }
                }
                if(dest!=IntPtr.Zero)target="#"+FPDFDest_GetDestPageIndex(doc,dest);
                if(target!=null)list.Add(new object[]{rect.left,h-rect.top,rect.right,h-rect.bottom,target});
            }
            return list;
        }
        static void Frame(IntPtr doc,int index,int width,BinaryWriter output){
            int total=FPDF_GetPageCount(doc);
            Require(total>0&&total<=100000&&index>=0&&index<total);
            IntPtr pg=FPDF_LoadPage(doc,index);
            Require(pg!=IntPtr.Zero);
            try{
                float w=FPDF_GetPageWidthF(pg),h=FPDF_GetPageHeightF(pg);
                Require(w>0&&h>0&&w<1e6&&h<1e6);
                var chars=new List<double[]>();
                var text=FPDFText_LoadPage(pg);
                if(text!=IntPtr.Zero)try{
                    int count=Math.Min(100000,FPDFText_CountChars(text));
                    for(int i=0;i<count;i++){
                        uint c=FPDFText_GetUnicode(text,i);
                        double left,right,bottom,top;
                        if(c==0||c==13||FPDFText_GetCharBox(text,i,out left,out right,out bottom,out top)==0)continue;
                        chars.Add(new double[]{c,Math.Round(left,2),Math.Round(h-top,2),Math.Round(right,2),Math.Round(h-bottom,2)});
                    }
                }finally{FPDFText_ClosePage(text);}
                var meta=new object[]{total,w,h,chars,Links(doc,pg,h)};
                byte[] header=Program.Utf8.GetBytes(new JavaScriptSerializer{MaxJsonLength=16*1024*1024}.Serialize(meta));
                output.Write(header.Length);output.Write(header);
                if(width==0)return;
                int height=(int)Math.Ceiling(width*(double)h/w);
                Require(width>0&&width<=3072&&height>0&&height<=16384&&(long)width*height<=16777216);
                var data=new byte[width*height*4];
                for(int i=0;i<data.Length;i++)data[i]=255;
                var handle=GCHandle.Alloc(data,GCHandleType.Pinned);
                try{
                    var bmp=FPDFBitmap_CreateEx(width,height,4,handle.AddrOfPinnedObject(),width*4);
                    Require(bmp!=IntPtr.Zero);
                    try{FPDF_RenderPageBitmap(bmp,pg,0,0,width,height,0,1);}
                    finally{FPDFBitmap_Destroy(bmp);}
                    output.Write(data);
                }finally{handle.Free();}
            }finally{FPDF_ClosePage(pg);}
        }
        struct Box {
            public double Left,Top,Right,Bottom;
        }
        static void Search(IntPtr doc,BinaryReader input,BinaryWriter output){
            int length=input.ReadInt32();
            Require(length>0&&length<=16384);
            byte[] bytes=input.ReadBytes(length);
            Require(bytes.Length==length);
            string query=Program.Utf8.GetString(bytes);
            Require(query.Length>0);
            var hits=new List<object>();
            int total=FPDF_GetPageCount(doc);
            for(int page=0;page<total&&hits.Count<5000;page++){
                var pg=FPDF_LoadPage(doc,page);
                if(pg==IntPtr.Zero)continue;
                try{
                    var text=FPDFText_LoadPage(pg);
                    if(text==IntPtr.Zero)continue;
                    try{
                        var line=new StringBuilder();
                        var coords=new List<Box>();
                        var indexes=new List<int>();
                        int count=Math.Min(100000,FPDFText_CountChars(text));
                        float height=FPDF_GetPageHeightF(pg);
                        for(int i=0;i<count;i++){
                            uint c=FPDFText_GetUnicode(text,i);
                            double l,r,b,t;
                            if(c==0||c==13||FPDFText_GetCharBox(text,i,out l,out r,out b,out t)==0)continue;
                            indexes.Add(coords.Count);
                            if(c>65535&&c<=0x10ffff){line.Append(Char.ConvertFromUtf32((int)c));indexes.Add(coords.Count);}
                            else line.Append((char)c);
                            coords.Add(new Box{Left=l,Top=height-t,Right=r,Bottom=height-b});
                        }
                        string value=line.ToString();
                        for(int begin=0;hits.Count<5000;){
                            int match=value.IndexOf(query,begin,StringComparison.OrdinalIgnoreCase);
                            if(match<0)break;
                            int start=indexes[match];
                            begin=match+query.Length;
                            int end=indexes[begin-1]+1;
                            // Live only needs the hit bounds after a search, not a copy of the PDF.
                            Box box=coords[start];
                            for(int j=start+1;j<end;j++){
                                var next=coords[j];
                                box.Left=Math.Min(box.Left,next.Left); box.Top=Math.Min(box.Top,next.Top);
                                box.Right=Math.Max(box.Right,next.Right); box.Bottom=Math.Max(box.Bottom,next.Bottom);
                            }
                            hits.Add(new object[]{page,start,end,coords[start].Left,coords[start].Top,
                                new[]{box.Left,box.Top,box.Right,box.Bottom}});
                        }
                    }finally{FPDFText_ClosePage(text);}
                }finally{FPDF_ClosePage(pg);}
            }
            output.Write(Program.Utf8.GetBytes(new JavaScriptSerializer().Serialize(hits)));
        }
        internal static void Run(string path,int index,int width,bool search){
            // Restrict native loading to the copy packaged with this tool.
            Require(File.Exists(Path.Combine(AppDomain.CurrentDomain.BaseDirectory,Dll)));
            using(var stream=path=="-"?Console.OpenStandardInput():File.OpenRead(path))
            using(var reader=new BinaryReader(stream))
            using(var output=new BinaryWriter(Console.OpenStandardOutput())){
                int length=path=="-"?reader.ReadInt32():checked((int)stream.Length);
                Require(length>4&&length<=256*1024*1024);
                byte[] bytes=reader.ReadBytes(length);
                Require(bytes.Length==length);
                var handle=GCHandle.Alloc(bytes,GCHandleType.Pinned);
                try{
                    FPDF_InitLibrary();
                    var doc=FPDF_LoadMemDocument64(handle.AddrOfPinnedObject(),(UIntPtr)length,IntPtr.Zero);
                    Require(doc!=IntPtr.Zero);
                    try{if(search)Search(doc,path=="-"?reader:new BinaryReader(Console.OpenStandardInput()),output);else Frame(doc,index,width,output);}finally{FPDF_CloseDocument(doc);}
                }finally{handle.Free();FPDF_DestroyLibrary();}
            }
        }
    }
}
