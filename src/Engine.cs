using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Web.Script.Serialization;

namespace Smooth
{
    internal sealed class Engine
    {
        internal readonly Catalog Catalog;
        internal readonly Windows Win;
        internal readonly string Self;
        internal Receipt Current {get; private set;}
        internal Engine(Catalog catalog, Windows win, string self)
        {
            Catalog=catalog;
            Win=win;
            Self=self;
            Current=Read();
        }
        internal bool Installed => Current!=null;
        internal bool Has(Component a) => Current?.Has(a.Id)==true;
        internal bool Upgrade => Installed && Current.Version!=Catalog.Version;
        internal long Size(ISet<string> apps) => new FileInfo(Self).Length + Catalog.Chosen(apps).Sum(a=>a.Bytes);
        internal Plan Choices()
        {
            var plan = new Plan { Desktop=Current?.Desktop==true, SendTo=Current?.SendTo==true };
            foreach(var a in Catalog.Apps)
            {
                if (Installed && !Has(a)) continue;
                plan.Apps.Add(a.Id);
                if (Has(a) && Win.AtLogin(a)) plan.Login.Add(a.Id);
                if (Current?.Group.Contains(a.Id)==true) plan.Group.Add(a.Id);
            }
            return plan;
        }
        Receipt Read()
        {
            if (!File.Exists(Win.Record)) return null;
            var saved=new JavaScriptSerializer().Deserialize<Receipt>(File.ReadAllText(Win.Record));
            if (saved?.Product!="SmoothPro.Center.v1" || saved.Installed==null || saved.Group==null ||
                !Version.TryParse(saved.Version,out var version) || saved.Installed.Keys.Any(k=>!Catalog.Apps.Any(a=>a.Id==k)))
                throw new InvalidDataException("安装记录与当前安装包不兼容，请使用对应版本的应用中心。");
            if (version>new Version(Catalog.Version))
                throw new InvalidDataException("已安装较新版本，请从开始菜单打开 Smooth Pro 应用中心。");
            return saved;
        }
        internal string ActionFor(Component a, Plan plan)
        {
            if (!plan.Apps.Contains(a.Id)) return Has(a) ? "移除" : "";
            if (!Has(a)) return "安装";
            if (Current.Installed[a.Id]!=a.Version) return "更新";
            if (plan.Repair==a.Id || plan.Repair=="*" || !File.Exists(a.Binary(Win.Root))) return "修复";
            return "保留";
        }
        static void GuardPath(string path, string root)
        {
            for (var current = path; current!=null; current=Path.GetDirectoryName(current))
            {
                if ((Directory.Exists(current) || File.Exists(current)) &&
                    (File.GetAttributes(current)&FileAttributes.ReparsePoint)!=0)
                    throw new IOException("程序目录中含有链接，未做更改。请先检查 "+current);
                if (Windows.Same(current,root)) return;
            }
            throw new IOException("无效的程序路径。");
        }
        internal static void RemoveEmpty(string folder)
        {
            try { Directory.Delete(folder,false); } catch(IOException) {} catch(UnauthorizedAccessException) {}
        }
        internal void Deploy(Plan plan, Action<int,string> progress)
        {
            var remove = plan.Apps.Count==0;
            if (remove && !Installed) throw new InvalidOperationException("请至少选择一个应用。");
            var managed=Windows.Same(Self,Win.Center);
            GuardPath(Win.Center,Win.Root);
            GuardPath(Win.Record,Win.Root);
            if (!Installed && (File.Exists(Win.Center) || managed))
                throw new IOException("已找到应用中心，但缺少安装记录。请先检查 " + Win.Root);
            var relevant=Catalog.Apps.Where(a=>Has(a)||plan.Apps.Contains(a.Id)).ToArray();
            var changed=relevant.Where(a=>ActionFor(a,plan)!="保留").ToArray();
            progress(4,"正在检查安装目录和应用状态");
            foreach (var a in relevant)
            {
                bool on=plan.Apps.Contains(a.Id);
                Win.Preflight(a,on,plan.Login.Contains(a.Id),changed.Contains(a));
                foreach(var name in a.Files)
                {
                    string path=a.FileAt(Win.Root,name);
                    GuardPath(path,Win.Root);
                    if (!Has(a) && File.Exists(path))
                        throw new IOException("保留已有的文件 " + path + "。请选择其他组件，或先移出原副本。");
                }
            }
            var next=remove ? null : plan.Record(Catalog);
            var replacing=!remove && !managed && (!File.Exists(Win.Center) || Catalog.Hash(Self)!=Catalog.Hash(Win.Center));
            var needed=changed.Where(a=>plan.Apps.Contains(a.Id)).Sum(a=>a.Bytes)+(replacing ? new FileInfo(Self).Length : 0);
            var disk=new DriveInfo(Path.GetPathRoot(Win.Root));
            if (needed>0 && disk.AvailableFreeSpace < needed + 4*1024*1024)
                throw new IOException("磁盘空间不足，请至少留出 " + Math.Ceiling(needed/1048576d+4) + " MB。");
            using (var tx=new Transaction(Win.Root))
            {
                int count=0;
                foreach (var a in changed)
                {
                    progress(10+45*count++/changed.Length, "正在"+(plan.Apps.Contains(a.Id) ? "校验 " : "准备移除 ")+a.Name);
                    if (plan.Apps.Contains(a.Id)) a.Extract(tx.Work);
                }
                string stagedCenter=Path.Combine(tx.Work,"Center.exe");
                if (replacing)
                {
                    File.Copy(Self,stagedCenter);
                    if (Catalog.Hash(Self)!=Catalog.Hash(stagedCenter)) throw new IOException("应用中心校验失败。");
                }
                progress(60,"正在应用所选更改");
                foreach(var a in changed)
                {
                    foreach (var file in a.Files)
                        tx.Replace(a.FileAt(Win.Root,file),plan.Apps.Contains(a.Id) ? a.FileAt(tx.Work,file) : null);
                }
                if (replacing || (remove && !managed)) tx.Replace(Win.Center,remove ? null : stagedCenter);
                progress(77,"正在设置启动方式和快捷方式");
                foreach (var a in relevant)
                {
                    bool on=plan.Apps.Contains(a.Id);
                    Win.Login(tx,a,on && plan.Login.Contains(a.Id));
                    string exe=a.Binary(Win.Root);
                    Win.Shortcut(tx,Win.ProgramMenu,a.Name,exe,on);
                    if (plan.Desktop || Current?.Desktop==true)
                        Win.Shortcut(tx,Win.Desktop,a.Name+" · "+a.Title,exe,on && plan.Desktop);
                    if (a.Id=="notepad" && (plan.SendTo || Current?.SendTo==true))
                        Win.Shortcut(tx,Win.SendTo,"Smooth Notepad (Smooth Pro)",exe,on && plan.SendTo);
                }
                Win.Shortcut(tx,Win.ProgramMenu,"Smooth Pro 应用中心",Win.Center,!remove);
                progress(92,"正在保存组件清单");
                Win.Register(tx,Catalog,next,remove ? 0 : Size(plan.Apps)/1024);
                var record=Path.Combine(tx.Work,"receipt.json");
                if (!remove) File.WriteAllText(record,new JavaScriptSerializer().Serialize(next),new UTF8Encoding(false));
                tx.Replace(Win.Record,remove ? null : record);
                if (remove && managed) Win.RemoveAfterExit();
                tx.Commit();
            }
            Current=next;
            foreach (var a in changed.Where(a=>!plan.Apps.Contains(a.Id)))
            {
                foreach (var name in a.Files)
                    for (var dir=Path.GetDirectoryName(a.FileAt(Win.Root,name)); dir!=null && !Windows.Same(dir,Win.Root); dir=Path.GetDirectoryName(dir))
                        RemoveEmpty(dir);
            }
            if (remove)
            {
                RemoveEmpty(Win.ProgramMenu);
                if (!managed) RemoveEmpty(Win.Root);
            }
            progress(100,remove ? "已卸载" : "已完成");
        }

        internal void Start(Component a,string args)
        {
            var binary=a.Binary(Win.Root);
            if (!Has(a) || !File.Exists(binary) || (Current.Installed[a.Id]==a.Version &&
                a.Files.Where(f=>f==a.Exe || f.EndsWith(".dll",StringComparison.OrdinalIgnoreCase))
                 .Any(f=>!File.Exists(a.FileAt(Win.Root,f)) || Catalog.Hash(a.FileAt(Win.Root,f))!=a.Hashes[f])))
                throw new IOException(a.Name+" 文件缺失或已改变，请先修复。");
            if (Win.Other(a) && !Win.Running(a) && args!="--preview")
                throw new InvalidOperationException("其他位置的 "+a.Name+" 正在运行。为避免共用配置发生冲突，请先退出旧副本。");
            if (a.Id=="pro" && (args=="" || args=="--try") && Process.GetProcessesByName("smooth").Length!=0)
                throw new InvalidOperationException("请先退出原版 Smooth，再启动 Smooth Pro。");
            var psi=new ProcessStartInfo(binary,args){WorkingDirectory=Path.GetDirectoryName(binary),UseShellExecute=false};
            using var child=Process.Start(psi);
            if (args=="--quit" || args=="--restore-explorer" || args=="--restore")
            {
                if(!child.WaitForExit(15000) || child.ExitCode!=0)
                    throw new IOException(a.Name+" 未能确认操作，请在应用设置中检查。");
            }
        }
    }
}
