# Query only limited process information; do not request debug rights or VM access.
if (-not ('Switcher.ProcessMetadata' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using System.Text;
namespace Switcher {
 public static class ProcessMetadata {
  [DllImport("kernel32.dll",SetLastError=true)] static extern IntPtr OpenProcess(uint access,bool inherit,int pid);
  [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool QueryFullProcessImageName(IntPtr h,int flags,StringBuilder text,ref int count);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("ntdll.dll")] static extern int NtQueryInformationProcess(IntPtr h,int cls,IntPtr data,int length,out int returned);
  [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern SafeFileHandle CreateFile(string path,uint access,uint share,IntPtr security,uint disposition,uint flags,IntPtr template);
  [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern uint GetFinalPathNameByHandle(SafeFileHandle h,StringBuilder path,int length,uint flags);
  public static string ResolveImagePath(string path) {
   using(var h=CreateFile(path,0,7,IntPtr.Zero,3,0x02000000,IntPtr.Zero)) {
    if(h.IsInvalid)return "";
    var buffer=new StringBuilder(32768);
    uint length=GetFinalPathNameByHandle(h,buffer,buffer.Capacity,0);
    if(length==0||length>=buffer.Capacity)return "";
    string value=buffer.ToString();
    if(value.StartsWith(@"\\?\UNC\",StringComparison.OrdinalIgnoreCase))return @"\\"+value.Substring(8);
    return value.StartsWith(@"\\?\",StringComparison.Ordinal)?value.Substring(4):value;
   }
  }
  static string QueryImage(IntPtr h) {
   var buffer=new StringBuilder(32768);int count=buffer.Capacity;
   return QueryFullProcessImageName(h,0,buffer,ref count)?buffer.ToString():"";
  }
  public static string ReadImage(int pid) {
   IntPtr h=OpenProcess(0x1000,false,pid);
   if(h==IntPtr.Zero)return "";
   try{return QueryImage(h);}finally{CloseHandle(h);}
  }
  public static string[] Read(int pid) {
   IntPtr h=OpenProcess(0x1000,false,pid);
   if(h==IntPtr.Zero)return new[]{"",""};
   try {
    string image=QueryImage(h);
    int size;NtQueryInformationProcess(h,60,IntPtr.Zero,0,out size);
    if(size<=0||size>1048576)return new[]{image,""};
    IntPtr data=Marshal.AllocHGlobal(size);
    try {
     int returned;
     if(NtQueryInformationProcess(h,60,data,size,out returned)!=0)return new[]{image,""};
     int bytes=(ushort)Marshal.ReadInt16(data);
     IntPtr text=Marshal.ReadIntPtr(data,IntPtr.Size==8?8:4);
     long offset=text.ToInt64()-data.ToInt64();
     if(bytes%2!=0||offset<0||offset+bytes>size)return new[]{image,""};
     return new[]{image,Marshal.PtrToStringUni(text,bytes/2)};
    }finally{Marshal.FreeHGlobal(data);}
   }finally{CloseHandle(h);}
  }
 }
}
'@
}
