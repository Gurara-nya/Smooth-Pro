using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using static System.Environment;
using static System.IO.Path;

namespace Smooth
{
    internal sealed class Windows
    {
        public readonly string Root, ProgramMenu, Desktop, SendTo, Prefix;
        public string Center => Combine(Root, "Smooth Center.exe");
        public string Record => Combine(Root, "suite.json");
        public const string Uninstall = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\SmoothPro.Center";
        public const string Run = @"Software\Microsoft\Windows\CurrentVersion\Run";
        public const string Url = "https://github.com/Gurara-nya/Smooth-Pro";
        public Windows()
        {
            Root = Combine(GetFolderPath(SpecialFolder.LocalApplicationData), "Programs", "Smooth Suite");
            ProgramMenu = Combine(GetFolderPath(SpecialFolder.Programs), "Smooth Pro Suite");
            Desktop = GetFolderPath(SpecialFolder.DesktopDirectory);
            SendTo = GetFolderPath(SpecialFolder.SendTo);
            Prefix = "";
        }
#if CHECKS
        public Windows(string test)
        {
            Root = Combine(test, "Smooth Suite");
            ProgramMenu = Combine(test, "Menu");
            Desktop = Combine(test, "Desktop");
            SendTo = Combine(test, "SendTo");
            Prefix = @"Software\Smooth-Center-Test-" + Guid.NewGuid().ToString("N") + @"\";
        }
#endif

        public static bool Same(string a, string b) => string.Equals(a,b,StringComparison.OrdinalIgnoreCase);
        public string Value(string key, string name)
        {
            using var k = Registry.CurrentUser.OpenSubKey(Prefix + key);
            return k?.GetValue(name) as string ?? "";
        }
        public static bool PointsTo(string command, string file)
        {
            var s = ExpandEnvironmentVariables(command.Trim());
            return Same(s,file) || Same(s,Quote(file)) ||
                   s.StartsWith(Quote(file)+" ",StringComparison.OrdinalIgnoreCase) ||
                   s.StartsWith(file+" ",StringComparison.OrdinalIgnoreCase);
        }
        public static string Quote(string value) => "\"" + value + "\"";
        public bool AtLogin(Component a) => PointsTo(Value(Run, a.Name),a.Binary(Root));
        public bool OwnsFolders(Component a)
        {
            var verbs = new[]{@"Folder\shell\open", @"Folder\shell\explore", @"Directory\shell\open",
                @"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow",
                @"CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\shell\open",
                @"CLSID\{20D04FE0-3AEA-1069-A2D8-08002B30309D}\shell\open"};
            return a.Id=="files" && verbs.Any(v =>
                PointsTo(Value(@"Software\Classes\" + v + @"\command", ""),a.Binary(Root)));
        }

        public void Preflight(Component a, bool chosen, bool login, bool changing)
        {
            if (changing && Running(a))
                throw new IOException("请先保存工作并退出 " + a.Name + "。如果仍在后台运行，请从「使用与联动」退出后重试。");
            string loginCommand = Value(Run, a.Name);
            if (chosen && login && loginCommand.Length != 0 && !PointsTo(loginCommand, a.Binary(Root)))
                throw new IOException(a.Name + " 的另一份副本已设置登录启动。请取消本次登录启动选项，或先在旧版中关闭它。");
            if (a.Id == "files")
            {
                if ((!chosen || !login) && OwnsFolders(a))
                    throw new IOException("Files 仍负责打开文件夹。请先在「使用与联动」还原 Windows 资源管理器，再关闭登录启动或移除。");
                if (!chosen && PointsTo(Value(@"Software\Classes\SmoothFiles.Archive\shell\open\command",""), a.Binary(Root)))
                    throw new IOException("请先在 Files 的「系统集成」关闭压缩包的打开方式注册，再移除 Files。");
            }
        }
        public bool Running(Component a) => Processes(a).Any(p => Same(p,a.Binary(Root)));
        public bool Other(Component a) => Processes(a).Any(p => !Same(p,a.Binary(Root)));
        private IEnumerable<string> Processes(Component a)
        {
#if CHECKS
            if (Prefix.Length>0) yield break;
#endif
            var list = new List<string>();
            foreach (var p in Process.GetProcessesByName(GetFileNameWithoutExtension(a.Exe)))
            {
                using (p)
                {
                    try { list.Add(p.MainModule.FileName); }
                    catch (InvalidOperationException) { }
                    catch (System.ComponentModel.Win32Exception) { }
                }
            }
            foreach (string path in list) yield return path;
        }

        // Use the native login value so settings in either program remain authoritative.
        public void Login(Transaction tx, Component a, bool on)
        {
            if (on == AtLogin(a)) return;
            if (on && Value(Run, a.Name).Length > 0)
                throw new IOException("已有其他登录启动项 " + a.Name);
            tx.Value(Prefix+Run, a.Name, on ? (Quote(a.Binary(Root)) + " " + a.LoginArgs).TrimEnd() : null);
        }

        public void Register(Transaction tx, Catalog catalog, Receipt record, long kb)
        {
            var key = Prefix + Uninstall;
            var old = Value(Uninstall, "InstallLocation");
            if (!string.IsNullOrEmpty(old) && !Same(old, Root))
                throw new IOException("另一份应用中心已注册，请先通过它管理已安装的应用。");
            var props = new Dictionary<string,object> {
                ["DisplayName"]="Smooth Pro · 应用中心", ["DisplayIcon"]=Quote(Center)+",0",
                ["DisplayVersion"]=catalog.Version, ["Publisher"]="Gurara-nya",
                ["InstallLocation"]=Root, ["URLInfoAbout"]=Url, ["EstimatedSize"]=(int)kb,
                ["UninstallString"]=Quote(Center)+" --uninstall", ["ModifyPath"]=Quote(Center)+" --manage",
                ["NoRepair"]=1
            };
            foreach (var p in props) tx.Value(key, p.Key, record == null ? null : p.Value);
            if (record == null) Transaction.EmptyKey(key);
        }

        public void Shortcut(Transaction tx, string directory, string name, string exe, bool present)
        {
            var file = Combine(directory, name+".lnk");
            if (!File.Exists(file) && !present) return;
            var t = Type.GetTypeFromProgID("WScript.Shell",true);
            dynamic shell = Activator.CreateInstance(t);
            try
            {
                if (File.Exists(file))
                {
                    dynamic old = shell.CreateShortcut(file);
                    try
                    {
                        if (!Same((string)old.TargetPath, exe) || !string.IsNullOrEmpty((string)old.Arguments))
                        {
                            if (present) throw new IOException("保留已有的快捷方式 " + file + "。请先改名或关闭对应选项。");
                            return;
                        }
                        if (present) return;
                    }
                    finally { Marshal.FinalReleaseComObject(old); }
                }
                // Copy through a sibling temporary file. OneDrive and the start
                // menu can be on a different drive from the program directory.
                if (present)
                {
                    string tmp = Combine(tx.Work, Guid.NewGuid().ToString("N")+".lnk");
                    dynamic link = shell.CreateShortcut(tmp);
                    try
                    {
                        link.TargetPath=exe;
                        link.WorkingDirectory=GetDirectoryName(exe);
                        link.IconLocation=Quote(exe)+",0";
                        link.Description=name;
                        link.Save();
                    }
                    finally { Marshal.FinalReleaseComObject(link); }
                    tx.Shortcut(file,File.ReadAllBytes(tmp));
                }
                else tx.Shortcut(file,null);
            }
            finally { Marshal.FinalReleaseComObject(shell); }
        }

        // The manager image can be locked until its own process exits. The
        // helper receives a single literal path and never traverses a directory.
        public void RemoveAfterExit()
        {
            var ps = Combine(GetFolderPath(SpecialFolder.System), @"WindowsPowerShell\v1.0\powershell.exe");
            var command = @"
$ErrorActionPreference = 'Stop'
Wait-Process -Id ([int]$env:SMOOTH_CENTER_PID) -ErrorAction SilentlyContinue
$f = $env:SMOOTH_CENTER_FILE
if ([IO.File]::Exists($f) -and ![IO.File]::Exists($env:SMOOTH_CENTER_RECORD)) {
  $sha = [Security.Cryptography.SHA256]::Create()
  $stream = [IO.File]::OpenRead($f)
  try { $actual = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','') }
  finally { $stream.Dispose(); $sha.Dispose() }
  if ($actual -eq $env:SMOOTH_CENTER_HASH -and ![IO.File]::Exists($env:SMOOTH_CENTER_RECORD)) {
    [IO.File]::Delete($f)
    try { [IO.Directory]::Delete([IO.Path]::GetDirectoryName($f),$false) } catch [IO.IOException] {}
  }
}";
            var info = new ProcessStartInfo(ps,"-NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -Command \""+command+"\"") {
                CreateNoWindow=true,UseShellExecute=false,WorkingDirectory=GetFolderPath(SpecialFolder.System)
            };
            info.EnvironmentVariables["SMOOTH_CENTER_PID"]=Process.GetCurrentProcess().Id.ToString();
            info.EnvironmentVariables["SMOOTH_CENTER_FILE"]=Center;
            info.EnvironmentVariables["SMOOTH_CENTER_RECORD"]=Record;
            info.EnvironmentVariables["SMOOTH_CENTER_HASH"]=Catalog.Hash(Center);
            Process.Start(info).Dispose();
        }
    }
}
