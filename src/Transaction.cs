using System;
using System.Collections.Generic;
using System.IO;
using Microsoft.Win32;

namespace Smooth
{
    // All package content is validated before the first replacement. Changes are
    // reversible in reverse order, including links on redirected known folders.
    internal sealed class Transaction : IDisposable
    {
        readonly Stack<Action> undo = new Stack<Action>();
        public string Work { get; }
        public Transaction(string root)
        {
            Work = Path.Combine(root,".setup-"+Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(Work);
        }
        public void Replace(string destination, string staged)
        {
            if (File.Exists(destination))
            {
                string copy = Path.Combine(Work, Guid.NewGuid().ToString("N"));
                File.Move(destination,copy);
                undo.Push(()=>File.Move(copy,destination));
            }
            if (staged == null) return;
            Directory.CreateDirectory(Path.GetDirectoryName(destination));
            File.Move(staged,destination);
            undo.Push(()=>File.Delete(destination));
        }
        public void Shortcut(string file,byte[] data)
        {
            byte[] previous = File.Exists(file) ? File.ReadAllBytes(file) : null;
            if (data!=null) Directory.CreateDirectory(Path.GetDirectoryName(file));
            if(previous!=null) File.Delete(file);
            undo.Push(()=> {
                if (previous!=null) File.WriteAllBytes(file,previous);
                else File.Delete(file);
            });
            if (data!=null) File.WriteAllBytes(file,data);
        }
        public void Value(string path,string name,object data)
        {
            using var existing=Registry.CurrentUser.OpenSubKey(path);
            var old = existing?.GetValue(name,null,RegistryValueOptions.DoNotExpandEnvironmentNames);
            if (object.Equals(old,data)) return;
            var kind=old==null ? RegistryValueKind.None : existing.GetValueKind(name);
            var wasNew=existing==null;
            undo.Push(()=> {
                using (var k=Registry.CurrentUser.CreateSubKey(path))
                {
                    if (old==null) k.DeleteValue(name,false);
                    else k.SetValue(name,old,kind);
                }
                if(wasNew) EmptyKey(path);
            });
            using var key=Registry.CurrentUser.CreateSubKey(path);
            if (data==null) key.DeleteValue(name,false);
            else key.SetValue(name,data);
        }
        public static void EmptyKey(string path)
        {
            using var key=Registry.CurrentUser.OpenSubKey(path);
            if (key!=null && key.SubKeyCount==0 && key.ValueCount==0)
                Registry.CurrentUser.DeleteSubKey(path,false);
        }
        public void Commit() => undo.Clear();
        public void Dispose()
        {
            Exception failure=null;
            while (undo.Count>0)
            {
                try { undo.Pop()(); }
                catch(Exception e) { failure=e; }
            }
            if (failure!=null)
                throw new IOException("部分内容未能回退，请保留备份目录 " + Work + "。"+failure.Message,failure);
            // Work is always a fresh private staging directory, never a component folder.
            try { Directory.Delete(Work,true); } catch(IOException) {} catch(UnauthorizedAccessException) {}
        }
    }
}
