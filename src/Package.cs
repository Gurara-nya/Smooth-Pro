using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Web.Script.Serialization;

[assembly: AssemblyTitle("Smooth Pro · 应用中心")]
[assembly: AssemblyCompany("Gurara-nya")]
[assembly: AssemblyProduct("Smooth Pro")]
[assembly: AssemblyDescription("Smooth Pro 安装与管理")]

namespace Smooth
{
    public sealed class Component
    {
        public string Id { get; set; }
        public string Version { get; set; }
        public string Name { get; set; }
        public string Title { get; set; }
        public string Folder { get; set; }
        public string Exe { get; set; }
        public string Icon { get; set; }
        public string Color { get; set; }
        public string Summary { get; set; }
        public string Hint { get; set; }
        public string LaunchArgs { get; set; }
        public string LoginArgs { get; set; }
        public long Bytes { get; set; }
        public int Offset { get; set; }
        public string[] Files { get; set; }
        public Dictionary<string, string> Hashes { get; set; }

        public string DirectoryAt(string root) => Path.GetFullPath(Path.Combine(root, Folder));
        public string Binary(string root) => Path.Combine(DirectoryAt(root), Exe);
        public string FileAt(string root, string name) => Path.GetFullPath(Path.Combine(DirectoryAt(root), name));

        public void Extract(string root)
        {
            using var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream(Id);
            stream.Position = Offset;
            using var data = new MemoryStream((int)(stream.Length - Offset));
            stream.CopyTo(data);
            data.Position=0;
            using var zip = new ZipArchive(data, ZipArchiveMode.Read);
            foreach (var file in Files)
            {
                string destination = FileAt(root, file);
                Directory.CreateDirectory(Path.GetDirectoryName(destination));
                var entry = zip.GetEntry(file) ?? throw new InvalidDataException(file);
                using (var input = entry.Open())
                using (var output = File.Open(destination, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                    input.CopyTo(output);
                if (Catalog.Hash(destination) != Hashes[file])
                    throw new InvalidDataException(Name + " 校验失败，请重新下载安装包。");
            }
        }
    }

    public sealed class Link
    {
        public string[] Needs { get; set; }
        public string Unless { get; set; }
        public string Title { get; set; }
        public string Text { get; set; }
        public bool Available(ISet<string> selected) =>
            Needs.All(selected.Contains) && (Unless == null || !selected.Contains(Unless));
    }

    public sealed class Catalog
    {
        public string Version { get; set; }
        public Component[] Apps { get; set; }
        public Link[] Links { get; set; }
        public Component Find(string key) => Apps.First(a => a.Id == key);
        public IEnumerable<Component> Chosen(ISet<string> ids) => Apps.Where(a => ids.Contains(a.Id));
        public static Catalog Load()
        {
            using var s = Assembly.GetExecutingAssembly().GetManifestResourceStream("catalog");
            using var r = new StreamReader(s, Encoding.UTF8);
            return new JavaScriptSerializer().Deserialize<Catalog>(r.ReadToEnd());
        }
        public static string Hash(string path)
        {
            using var hash = SHA256.Create();
            using var file = File.OpenRead(path);
            return BitConverter.ToString(hash.ComputeHash(file)).Replace("-", "").ToLowerInvariant();
        }
    }

    // Only app identifiers and user choices are persisted. Paths and commands
    // always come from the embedded catalog, never from the local receipt.
    public sealed class Receipt
    {
        public string Product { get; set; }
        public string Version { get; set; }
        public Dictionary<string, string> Installed { get; set; } = new Dictionary<string, string>();
        public string[] Group { get; set; } = Array.Empty<string>();
        public bool Desktop { get; set; }
        public bool SendTo { get; set; }
        public bool Has(string id) => Installed.ContainsKey(id);
    }

    internal sealed class Plan
    {
        internal HashSet<string> Apps = new HashSet<string>();
        internal HashSet<string> Group = new HashSet<string>();
        internal HashSet<string> Login = new HashSet<string>();
        internal bool Desktop, SendTo;
        internal string Repair;
        internal Receipt Record(Catalog c)
        {
            return new Receipt {
                Product = "SmoothPro.Center.v1", Version = c.Version,
                Installed = c.Chosen(Apps).ToDictionary(a => a.Id, a => a.Version),
                Group = c.Chosen(Apps).Where(a => Group.Contains(a.Id)).Select(a => a.Id).ToArray(),
                Desktop = Desktop, SendTo = SendTo && Apps.Contains("notepad")
            };
        }
    }
}
