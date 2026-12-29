using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Diagnostics;
using System.Threading;
using System.Windows.Threading;
using Microsoft.Win32;

namespace Smooth
{
    internal static class Checks
    {
        static int count;
        static void Verify(bool condition,string description)
        {
            if (!condition) throw new Exception(description);
            count++;
        }
        static void Reject(Action action,string label)
        {
            try {action();}
            catch(IOException) {count++;return;}
            catch(InvalidDataException) {count++;return;}
            catch(InvalidOperationException) when(label=="empty install") {count++;return;}
            throw new Exception("Expected rejection of "+label);
        }
        static string output;
        static Catalog data;
        static void Layout(Center ui)
        {
            var s=new Size(Center.Width,Center.Height);
            ui.root.Measure(s);
            ui.root.Arrange(new Rect(s));
            ui.root.UpdateLayout();
        }
        static void Snapshot(Center ui,string name)
        {
            Layout(ui);
            if(data.Apps.Length==3)
                Verify(!Find<ScrollViewer>(ui.root).Any(v=>v.ScrollableHeight>1.0),"unexpected overflow on "+name);
            var bmp=new RenderTargetBitmap(Center.Width*2,Center.Height*2,192,192,PixelFormats.Pbgra32);
            bmp.Render(ui.root);
            var png=new PngBitmapEncoder();
            png.Frames.Add(BitmapFrame.Create(bmp));
            using var file=File.Create(Path.Combine(output,name+".png"));
            png.Save(file);
            Verify(file.Length>5000,"empty image");
        }
        static IEnumerable<T> Find<T>(DependencyObject obj) where T:DependencyObject
        {
            if(obj is T hit)yield return hit;
            for(int i=0;i<VisualTreeHelper.GetChildrenCount(obj);i++)
                foreach(var child in Find<T>(VisualTreeHelper.GetChild(obj,i)))yield return child;
        }
        static void Click(Center ui,string name)
        {
            Layout(ui);
            var b=Find<Button>(ui.root).FirstOrDefault(x=>AutomationProperties.GetName(x)==name && x.IsEnabled && x.IsHitTestVisible);
            Verify(b!=null,name+" button missing");
            b.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        }
        static void Deploy(Engine e,Plan p)
        {
            int last=-1;
            e.Deploy(p,(n,s)=>{Verify(n>=last,"nonmonotonic progress");last=n;});
            Verify(last==100,"incomplete operation");
        }
        static void WaitForPage(Center center,Page page)
        {
            var frame=new DispatcherFrame();
            var elapsed=Stopwatch.StartNew();
            var timer=new DispatcherTimer{Interval=TimeSpan.FromMilliseconds(20)};
            timer.Tick+=(s,e)=>{if (center.page!=Page.Progress || elapsed.Elapsed.TotalSeconds>=18)frame.Continue=false;};
            timer.Start();
            Dispatcher.PushFrame(frame);
            timer.Stop();
            Verify(center.page==page,"wanted "+page+", got "+center.page);
        }
        static void AssertFiles(Engine e,Plan plan)
        {
            var w=e.Win;
            var reread=new Engine(data,w,e.Self);
            Verify(reread.Installed==(plan.Apps.Count!=0),"receipt mismatch");
            foreach (var a in data.Apps)
            {
                bool on=plan.Apps.Contains(a.Id);
                Verify(reread.Has(a)==on,"missing recorded app");
                foreach (var name in a.Files)
                {
                    var file=a.FileAt(w.Root,name);
                    Verify(File.Exists(file)==on,"unexpected file "+file);
                    if(on)Verify(Catalog.Hash(file)==a.Hashes[name],name+" hash");
                }
                Verify(File.Exists(Path.Combine(w.ProgramMenu,a.Name+".lnk"))==on,"start menu");
                Verify(w.AtLogin(a)==(on && plan.Login.Contains(a.Id)),"login");
                Verify(File.Exists(Path.Combine(w.Desktop,a.Name+" · "+a.Title+".lnk"))==(on && plan.Desktop),"desktop");
            }
            Verify(File.Exists(w.Center)==reread.Installed,"center");
            Verify((w.Value(Windows.Uninstall,"UninstallString")!="")==reread.Installed,"uninstaller");
            Verify(File.Exists(Path.Combine(w.SendTo,"Smooth Notepad (Smooth Pro).lnk"))==
                (plan.SendTo && plan.Apps.Contains("notepad")),"send to link");
        }
        static void Test(string exe,string test)
        {
            var w=new Windows(test);
            try
            {
                var engine=new Engine(data,w,exe);
                var ui=new Center(engine,new Look{reduced=true});
                Snapshot(ui,"choose");
                Click(ui,"安装 Smooth Files");
                Verify(!ui.plan.Apps.Contains("files") && data.Links.Single(l=>l.Available(ui.plan.Apps)).Title=="共享外观与列表","partial link");
                Click(ui,"安装 Smooth Notepad");
                Click(ui,"安装 Smooth Pro");
                Layout(ui);
                Verify(!Find<Button>(ui.root).Single(x=>AutomationProperties.GetName(x)=="下一步").IsEnabled,"empty selection");
                Click(ui,"全部选择");
                Click(ui,"下一步");
                Verify(ui.page==Page.Options,"options");
                Click(ui,"完成后打开 Smooth Notepad");
                Click(ui,"登录时启动 Smooth Files");
                Click(ui,"发送到 Smooth Notepad");
                Verify(ui.plan.Group.SetEquals(new[]{"notepad"}) && ui.plan.Login.SetEquals(new[]{"files"}) && ui.plan.SendTo,"independent switches");
                Snapshot(ui,"options");
                Click(ui,"查看更改");
                Snapshot(ui,"review");
                Click(ui,"上一步");
                Click(ui,"切换深浅色");
                Snapshot(ui,"dark-options");
                Click(ui,"上一步");
                Snapshot(ui,"dark-choose");
                ui.Navigate(Page.Progress);
                Snapshot(ui,"progress");
                var sentinel=Path.Combine(w.Root,"Smooth Notepad","App","user-note.md");
                Directory.CreateDirectory(Path.GetDirectoryName(sentinel));
                File.WriteAllText(sentinel,"untouched");
                var pad=data.Find("notepad");
                var pro=data.Find("pro");
                var files=data.Find("files");
                Reject(()=>Deploy(engine,new Plan()),"empty install");
                var bad=new Plan();bad.Apps.Add("notepad");
                var hash=pad.Hashes[pad.Exe];
                pad.Hashes[pad.Exe]="bad";
                Reject(()=>Deploy(engine,bad),"corrupt component");
                pad.Hashes[pad.Exe]=hash;
                Verify(!File.Exists(w.Center) && !File.Exists(pad.Binary(w.Root)),"bad payload escaped");
                Directory.CreateDirectory(w.ProgramMenu);
                var conflict=Path.Combine(w.ProgramMenu,"Smooth Notepad.lnk");
                File.WriteAllBytes(conflict,Array.Empty<byte>());
                bad.Login.Add("notepad");
                Reject(()=>Deploy(engine,bad),"pre-existing link");
                Verify(!File.Exists(w.Center) && !w.AtLogin(pad) && !File.Exists(w.Record) && File.Exists(conflict)
                    && !File.Exists(pad.Binary(w.Root)),"late failure rollback");
                File.Delete(conflict);
                for(int mask=1;mask<8;mask++)
                {
                    var plan=new Plan{SendTo=(mask%2!=0),Desktop=(mask%2==0)};
                    for(int i=0;i<3;i++) if((mask&(1<<i))!=0)plan.Apps.Add(data.Apps[i].Id);
                    plan.Login.UnionWith(plan.Apps);
                    plan.Group.Add("notepad");
                    Deploy(engine,plan);
                    AssertFiles(engine,plan);
                    Verify(File.ReadAllText(sentinel)=="untouched","non-managed file changed");
                    Console.WriteLine("combination "+mask+" OK");
                }
                var installed=new Engine(data,w,w.Center);
                var manager=new Center(installed,new Look{reduced=true,dark=true});
                Snapshot(manager,"manage");
                Click(manager,"使用与联动");
                Snapshot(manager,"guide");
                Click(manager,"维护与卸载");
                Snapshot(manager,"maintenance");
                Click(manager,"卸载");
                Snapshot(manager,"uninstall");
                Click(manager,"返回应用中心");
                manager.Navigate(Page.Done);
                Snapshot(manager,"done");
                manager.Navigate(Page.Removed);
                Snapshot(manager,"removed");
                var inPlace=installed.Choices();
                inPlace.Login.Clear();
                inPlace.SendTo=false;
                Deploy(installed,inPlace);
                AssertFiles(installed,inPlace);
                string dll=pad.FileAt(w.Root,"lexilla.dll");
                File.WriteAllText(dll,"damage");
                inPlace.Repair="notepad";
                Deploy(installed,inPlace);
                AssertFiles(installed,inPlace);
                File.Delete(files.Binary(w.Root));
                Deploy(installed,installed.Choices());
                Verify(File.Exists(files.Binary(w.Root)),"missing executable repair");
                var path=w.Prefix+Windows.Run;
                using(var k=Registry.CurrentUser.CreateSubKey(path))
                    k.SetValue(pro.Name,"\"C:\\Other Folder\\smooth-pro.exe\"");
                var login=installed.Choices();login.Login.Add("pro");
                Reject(()=>Deploy(installed,login),"foreign login");
                var route=w.Prefix+@"Software\Classes\Folder\shell\open\command";
                using(var k=Registry.CurrentUser.CreateSubKey(route))k.SetValue("",Windows.Quote(files.Binary(w.Root))+" \"%1\"");
                Reject(()=>Deploy(engine,new Plan()),"active folder registration");
                using(var k=Registry.CurrentUser.CreateSubKey(route))k.DeleteValue("");
                var empty=new Plan();
                Deploy(engine,empty);
                AssertFiles(engine,empty);
                Verify(File.ReadAllText(sentinel)=="untouched","uninstall removed data");
                Verify(w.Value(Windows.Run,pro.Name).Contains("Other Folder"),"foreign login changed");
                Verify(!Directory.EnumerateFileSystemEntries(w.Root,".setup-*").Any(),"residual staging");
                var wizard=new Center(engine,new Look{reduced=true});
                Click(wizard,"安装 Smooth Pro");
                Click(wizard,"安装 Smooth Files");
                Click(wizard,"下一步");
                Click(wizard,"查看更改");
                Click(wizard,"开始安装");
                WaitForPage(wizard,Page.Done);
                Verify(engine.Current.Installed.Keys.SequenceEqual(new[]{"notepad"}),"wizard selection");
                Click(wizard,"进入应用中心");
                Click(wizard,"添加或移除");
                Click(wizard,"安装 Smooth Files");
                Click(wizard,"确认更改");
                Click(wizard,"应用更改");
                WaitForPage(wizard,Page.Done);
                Verify(engine.Has(files)&&engine.Has(pad)&&!engine.Has(pro),"wizard add");
                var uninstaller=new Center(engine,new Look{reduced=true},true);
                Click(uninstaller,"确认卸载");
                WaitForPage(uninstaller,Page.Removed);
                AssertFiles(engine,empty);
                Verify(File.ReadAllText(sentinel)=="untouched","UI uninstall removed data");
            }
            finally { Registry.CurrentUser.DeleteSubKeyTree(w.Prefix.TrimEnd('\\'),false); }
        }
        [STAThread]
        static int Main(string[] args)
        {
            if(args.Length==1 && args[0]=="--check-cleanup")
            {
                var self=System.Reflection.Assembly.GetExecutingAssembly().Location;
                var sandbox=Directory.GetParent(Path.GetDirectoryName(self));
                if(!sandbox.Name.StartsWith("test-") || !File.Exists(Path.Combine(sandbox.FullName,"cleanup-test")))return 3;
                var platform=new Windows(sandbox.FullName);
                if(!Windows.Same(self,platform.Center))return 4;
                platform.RemoveAfterExit();
                return 0;
            }
            var folder=Path.Combine(args[1],"test-"+Guid.NewGuid().ToString("N"));
            try
            {
                var app=new Application();
                SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext());
                data=Catalog.Load();
                output=Path.Combine(args[1],"preview");
                Directory.CreateDirectory(output);
                Test(args[0],folder);
                var probe=new Windows(folder);
                Directory.CreateDirectory(probe.Root);
                File.WriteAllText(Path.Combine(folder,"cleanup-test"),"");
                File.Copy(System.Reflection.Assembly.GetExecutingAssembly().Location,probe.Center);
                using(var p=Process.Start(new ProcessStartInfo(probe.Center,"--check-cleanup"){UseShellExecute=false,CreateNoWindow=true}))
                    Verify(p.WaitForExit(10000) && p.ExitCode==0,"cleanup probe failed");
                for(int i=0;i<120 && File.Exists(probe.Center);i++)Thread.Sleep(100);
                Verify(!File.Exists(probe.Center),"cleanup left manager executable");
                Console.WriteLine("PASS "+count+" assertions");
                return 0;
            }
            catch(Exception e){ Console.Error.WriteLine(e); return 1; }
            finally
            {
                if(Directory.Exists(folder)&&Path.GetFullPath(folder).StartsWith(Path.GetFullPath(args[1])+Path.DirectorySeparatorChar+"test-",StringComparison.OrdinalIgnoreCase))
                    Directory.Delete(folder,true);
            }
        }
    }
}
