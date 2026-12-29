using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;

namespace Smooth
{
    internal sealed partial class Center
    {
        static string Mb(long bytes)=> (bytes/1048576d).ToString("0.0")+" MB";
        Grid Frame(string title,string subtitle,out StackPanel body,out Grid footer)
        {
            var g=new Grid{Margin=new Thickness(28,29,31,25)};
            g.RowDefinitions.Add(new RowDefinition{Height=new GridLength(84)});
            g.RowDefinitions.Add(new RowDefinition{Height=new GridLength(1,GridUnitType.Star)});
            g.RowDefinitions.Add(new RowDefinition{Height=new GridLength(65)});
            var h=Place(g,Stack());
            h.VerticalAlignment=VerticalAlignment.Top;
            h.Margin=new Thickness(3,0,0,0);
            Place(h,Text(title,24,Ink,true));
            Place(h,Text(subtitle,13.5,Muted)).Margin=Gap(8);
            body=new StackPanel();
            Place(g,new ScrollViewer{Content=body,VerticalScrollBarVisibility=ScrollBarVisibility.Auto,
                HorizontalScrollBarVisibility=ScrollBarVisibility.Disabled,Focusable=false},0,1);
            footer=Place(g,Columns(-1,0,0),0,2);
            footer.Margin=Gap(16);
            return g;
        }
        void Actions(Grid footer,UIElement message,Button left,Button right)
        {
            if (message!=null)Place(footer,message);
            if(left!=null)Place(footer,left,1).Margin=new Thickness(0,0,10,0);
            if(right!=null) Place(footer,right,2);
        }
        StackPanel Card(StackPanel parent,double gap=0)
        {
            var stack=Stack();
            Place(parent,Box(stack,Panel,16,17)).Margin=Gap(gap);
            return stack;
        }
        T Line<T>(StackPanel card,T item,double height) where T:FrameworkElement
        {
            if(card.Children.Count!=0)Place(card,new Border{Height=1,Background=Rule});
            var holder=Box(item,null,0);
            holder.MinHeight=height;
            Place(card,holder);
            return item;
        }
        void Heading(StackPanel parent,string name,double gap=16)
        {
            Place(parent,Text(name,13,Muted,true)).Margin=new Thickness(4,gap,0,9);
        }
        StackPanel Two(string title,string detail,Brush label=null)
        {
            var pair=Stack();
            Place(pair,Text(title,14, label??Ink,true));
            if(!string.IsNullOrEmpty(detail)) Place(pair,Text(detail,12.8,Muted)).Margin=Gap(4);
            pair.Margin=new Thickness(0,6,10,6);
            return pair;
        }
        Grid Item(Component a,string detail,UIElement action)
        {
            var row=Columns(60,-1,0);
            Place(row,Icon(a));
            var text=Place(row,Stack(),1);
            var title=Place(text,Row());
            Place(title,Text(a.Name,15.5,Ink,true));
            Place(title,Text(a.Title,12.5,Muted)).Margin=new Thickness(9,2,0,0);
            Place(text,Text(detail,13,Muted)).Margin=Gap(5);
            Place(row,action,2);
            return row;
        }
        void Setting(StackPanel card,string label,string detail,UIElement action,double height=61)
        {
            var line=Columns(-1,0);
            Place(line,Two(label,detail));
            Place(line,action,1);
            Line(card,line,height);
        }
        static void Pick(ISet<string> set,string id,bool on)
        {
            if(on)set.Add(id);
            else set.Remove(id);
        }
        Grid Choose()
        {
            bool edit=engine.Installed;
            var g=Frame(edit?"更改应用":"选择要安装的应用",
                edit?"关闭开关可移除应用，笔记、草稿和偏好设置会保留。":"每款应用都可单独使用。以后可以在应用中心随时添加或移除。",
                out var body,out var footer);
            var card=Card(body);
            var state=Text("",13.5,Muted);
            var linkTitle=Text("",14,Ink,true);
            var linkText=Text("",13,Muted);
            var ready=Button("下一步",()=>Navigate(Page.Options),true);
            var flags=new Dictionary<string,Action<bool>>();
            var sizes=new Dictionary<Component,TextBlock>();
            void Refresh()
            {
                bool empty=plan.Apps.Count==0;
                ready.IsEnabled=!empty||edit;
                state.Text=empty?(edit?"将卸载全部应用和应用中心":"请选择至少一款应用"):
                  "已选 "+plan.Apps.Count+" 款   ·   共 "+Mb(engine.Size(plan.Apps));
                state.ToolTip="含应用中心和离线安装文件";
                foreach(var p in sizes)
                    p.Value.Text=engine.Has(p.Key)&&!plan.Apps.Contains(p.Key.Id)?"将移除":Mb(p.Key.Bytes);
                var link=catalog.Links.FirstOrDefault(l=>l.Available(plan.Apps));
                linkTitle.Text=link?.Title??(empty?"选择应用":"独立使用");
                linkText.Text=link?.Text??(empty?"安装和登录启动可以分别选择。":catalog.Chosen(plan.Apps).First().Hint);
            }
            foreach(var a in catalog.Apps)
            {
                var detail=Stack();
                var size=Place(detail,Text(Mb(a.Bytes),13,Muted));
                sizes[a]=size;
                size.HorizontalAlignment=HorizontalAlignment.Right;
                var version=Place(detail,Text("v"+a.Version,11.5,Muted));
                version.HorizontalAlignment=HorizontalAlignment.Right;
                version.Margin=Gap(3);
                detail.ToolTip=a.Version;
                detail.Margin=new Thickness(8,0,13,0);
                var right=Row();
                Place(right,detail);
                Place(right,Switch("安装 "+a.Name,plan.Apps.Contains(a.Id),on=>{
                    Pick(plan.Apps,a.Id,on);
                    Refresh();
                },out var set));
                flags[a.Id]=set;
                var row=Item(a,a.Summary,right);
                row.ToolTip=a.Hint;
                Line(card,row,88);
            }
            var info=Columns(40,-1);
            Place(info,Glyph("\uE71B",18,Strong)).VerticalAlignment=VerticalAlignment.Center;
            var copy=Place(info,Stack(),1);
            Place(copy,linkTitle);
            Place(copy,linkText).Margin=Gap(5);
            var box=Place(body,Box(info,Tinted,16,10,13));
            box.Margin=Gap(17);
            box.MinHeight=89;
            var all=Button("全部选择",()=>{foreach(var f in flags){plan.Apps.Add(f.Key);f.Value(true);}Refresh();});
            Actions(footer,state,all,ready);
            Refresh();
            return g;
        }

        Grid Options()
        {
            var g=Frame("启动与入口","选择安装后打开的应用，这个组合也会保存在应用中心。",out var body,out var footer);
            if(plan.Apps.Count==0)
            {
                Place(body,Box(Two("将移除全部应用","应用中心也会一并卸载。返回上一步可以保留需要的应用。"),Panel,16,18,12));
            }
            else
            {
                var table=Card(body);
                Grid Columns3()=>Columns(-1,114,114);
                var top=Columns3();
                Place(top,Text("应用",12.5,Muted,true));
                Place(top,Text("完成后打开",12.5,Muted,true),1).HorizontalAlignment=HorizontalAlignment.Center;
                Place(top,Text("登录时启动",12.5,Muted,true),2).HorizontalAlignment=HorizontalAlignment.Center;
                Line(table,top,39);
                foreach (var a in catalog.Chosen(plan.Apps))
                {
                    var line=Columns3();
                    var label=Place(line,Row());
                    Place(label,Text(a.Name,14,Ink,true));
                    if(a.Id=="files") Place(label,Text("登录时仅后台",12,Muted)).Margin=new Thickness(11,0,0,0);
                    Place(line,Switch("完成后打开 "+a.Name,plan.Group.Contains(a.Id),v=>Pick(plan.Group,a.Id,v),out _),1)
                        .HorizontalAlignment=HorizontalAlignment.Center;
                    var login=Place(line,Switch("登录时启动 "+a.Name,plan.Login.Contains(a.Id),v=>Pick(plan.Login,a.Id,v),out _),2);
                    login.HorizontalAlignment=HorizontalAlignment.Center;
                    if(win.OwnsFolders(a))
                    {
                        login.IsEnabled=false;
                        login.ToolTip="接管文件夹时需要登录启动。";
                    }
                    Line(table,line,51);
                }
                if(plan.Apps.Contains("pro"))
                    Place(body,Text("Pro 完成后以试用模式打开，保留系统任务栏。登录启动使用完整模式。",12.5,Muted))
                        .Margin=new Thickness(4,10,0,0);
                Heading(body,"快捷方式",16);
                var links=Card(body);
                Setting(links,"桌面快捷方式","开始菜单始终保留应用中心和各应用的入口。",
                    Switch("桌面快捷方式",plan.Desktop,v=>plan.Desktop=v,out _),58);
                if(plan.Apps.Contains("notepad"))
                    Setting(links,"发送到 Smooth Notepad","从文件的「发送到」菜单用笔记打开。",Switch("发送到 Smooth Notepad",plan.SendTo,v=>plan.SendTo=v,out _),58);
            }
            Actions(footer,Text("只为当前 Windows 用户设置",13,Muted),Button("上一步",()=>Navigate(Page.Apps)),Button("查看更改",()=>Navigate(Page.Review),true));
            return g;
        }

        Grid Review()
        {
            bool remove=plan.Apps.Count==0;
            var g=Frame(remove?"卸载 Smooth Pro":engine.Installed?"确认更改":"准备安装",
                remove?"将移除以下程序、应用中心及其快捷方式，保留个人数据。":"安装不修改默认文件关联，也不会自动接管 Windows 资源管理器。",
                out var body,out var footer);
            var card=Card(body);
            foreach(var a in catalog.Apps)
            {
                string action=engine.ActionFor(a,plan);
                if(action=="")continue;
                var line=Columns(-1,0,79);
                Place(line,Text(a.Name,14,Ink,true));
                var choices=new List<string>();
                if (plan.Apps.Contains(a.Id))
                {
                    if(plan.Repair==null && plan.Group.Contains(a.Id))choices.Add(a.Id=="pro"?"完成后试用":"完成后打开");
                    if(plan.Login.Contains(a.Id))choices.Add("登录启动");
                }
                Place(line,Text(string.Join("  ·  ",choices),12.5,Muted),1);
                Place(line,Text(action,13.5,action=="移除"?Danger:Strong,true),2).HorizontalAlignment=HorizontalAlignment.Right;
                Line(card,line,56);
            }
            Heading(body,remove?"移除前":"安装位置");
            var info=Card(body);
            if(!remove)
            {
                var path=Text(@"%LOCALAPPDATA%\Programs\Smooth Suite",13,Ink,true);
                path.ToolTip=win.Root;
                Line(info,path,49);
                var items=new List<string>{"开始菜单"};
                if(plan.Desktop)items.Add("桌面快捷方式");
                if(plan.SendTo && plan.Apps.Contains("notepad"))items.Add("发送到笔记");
                Line(info,Text(string.Join("   ·   ",items),13,Muted),47);
            }
            else
            {
                Line(info,Two("请先保存工作并退出应用","若已启用系统接管、压缩包注册或 AI 联动，请先在对应应用解除。"),75);
            }
            var removingPro=engine.Current?.Has("pro")==true&&!plan.Apps.Contains("pro");
            string extra=remove?"原有笔记、草稿、设置和共享列表将保留在各自的数据目录。":
                removingPro?"移除 Pro 前，请先关闭已启用的 AI 联动。":"现有独立版本会保留。应用共用原有设置与数据，请避免同时运行两份。";
            Place(body,Text(extra,12.8,Muted)).Margin=new Thickness(4,15,5,0);
            Actions(footer,Text(remove?"此操作会移除程序文件":"安装后占用约 "+Mb(engine.Size(plan.Apps)),13,Muted),
                Button(remove?"返回选择":"上一步",()=>Navigate(remove?Page.Apps:Page.Options)),
                Button(remove?"确认卸载":engine.Installed?"应用更改":"开始安装",Deploy,true));
            return g;
        }
    }
}
