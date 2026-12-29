using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Smooth
{
    internal sealed partial class Center
    {
        Grid Progress()
        {
            var g=Frame(plan.Apps.Count==0?"正在卸载":"正在部署应用","请保持应用中心打开，完成后会显示结果。",out var body,out _);
            var card=Card(body,65);
            var logo=Place(card,Brand(48));
            logo.Margin=Gap(40,22);
            var line=Columns(-1,0);
            progressText=Place(line,Text("正在准备文件",14,Ink,true));
            percent=Place(line,Text("0%",13,Strong,true),1);
            Place(card,line).Margin=new Thickness(16,0,16,18);
            progressBar=new ScaleTransform(.001,1);
            var fill=Box(null,Accent,4);
            fill.RenderTransform=progressBar;
            var track=Place(card,Box(fill,Soft,4));
            track.Height=8;
            track.Margin=new Thickness(16,0,16,37);
            return g;
        }
        async void Deploy()
        {
            if(working)return;
            Navigate(Page.Progress);
            working=true;
            var task=new TaskCompletionSource<bool>();
            void Update(int n,string message)
            {
                root.Dispatcher.InvokeAsync(()=>{
                    percent.Text=n+"%"; progressText.Text=message;
                    Motion.To(progressBar,ScaleTransform.ScaleXProperty,n/100d,22);
                });
            }
            var worker=new Thread(()=>{
                try { engine.Deploy(plan,Update); task.SetResult(true); }
                catch(Exception ex){task.SetException(ex);}
            }){IsBackground=true};
            worker.SetApartmentState(ApartmentState.STA);
            worker.Start();
            try
            {
                await task.Task;
                await Task.Delay(Motion.Off?10:370);
            }
            catch(Exception ex)
            {
                working=false;
                Navigate(Page.Review);
                Notice(ex.Message);
                return;
            }
            working=false;
            bool start=plan.Repair==null;
            plan=engine.Choices();
            Navigate(engine.Installed?Page.Done:Page.Removed);
            if(engine.Installed && start && plan.Group.Count>0) StartGroup();
        }
        Grid Done()
        {
            var g=Frame("应用已就绪","下次从开始菜单打开「Smooth Pro 应用中心」，可继续管理这些应用。",out var body,out var footer);
            var card=Card(body);
            foreach(var a in catalog.Chosen(plan.Apps))
            {
                var button=Button(a.Id=="pro"?"试用":"打开",()=>Launch(a,a.LaunchArgs),false,true);
                Line(card,Item(a,a.Hint,button),86);
            }
            var info=Card(body,16);
            Setting(info,"第一次使用","了解中转站、原件定位和恢复 Windows 设置的方法。",Button("查看指南",()=>Navigate(Page.Guide),false,true),75);
            Actions(footer,null,Button("完成",Close),Button("进入应用中心",()=>Navigate(Page.Manage),true));
            return g;
        }
        Grid Removed()
        {
            var g=Frame("已卸载 Smooth Pro","原有设置、笔记和草稿已保留。",out var body,out var footer);
            Place(body,Box(Two("下次使用","重新运行安装包，即可再次选择需要的应用。"),Panel,16,19,10));
            Actions(footer,null,null,Button("关闭",Close,true));
            return g;
        }
        void Edit()
        {
            plan=engine.Choices();
            Navigate(Page.Apps);
        }
        void Uninstall()
        {
            plan=engine.Choices();
            plan.Apps.Clear();
            Navigate(Page.Review);
        }
        void Repair(string id)
        {
            plan=engine.Choices();
            plan.Repair=id;
            Navigate(Page.Review);
        }

        async void Launch(Component a,string args)
        {
            try
            {
                await Task.Run(()=>engine.Start(a,args));
                bool control=args=="--quit"||args=="--restore"||args=="--restore-explorer";
                if(control) Notice(args=="--quit"?"已发送退出请求。":"已执行恢复命令。");
                if (page==Page.Manage || page==Page.Tools || page==Page.Guide)
                {
                    await Task.Delay(520);
                    RefreshStatus();
                }
            }
            catch(Exception ex) {Notice(ex.Message);}
        }
        async void StartGroup()
        {
            var errors=new List<string>();
            var list=catalog.Chosen(plan.Group).Where(engine.Has).ToArray();
            foreach(var a in list)
            {
                try { await Task.Run(()=>{if(a.Id!="pro" || !win.Running(a))engine.Start(a,a.LaunchArgs);}); }
                catch(Exception ex) { errors.Add(ex.Message); }
            }
            if(errors.Count>0)Notice(string.Join("\n",errors));
            else if(page==Page.Manage)Notice("已为启动组合中的 "+list.Length+" 款应用检查并发送启动请求。");
            await Task.Delay(600);
            RefreshStatus();
        }
        readonly Dictionary<Component,TextBlock> badges=new Dictionary<Component,TextBlock>();
        void RefreshStatus()
        {
            if(page!=Page.Manage)return;
            foreach(var pair in badges)
            {
                var a=pair.Key;
                var status=!File.Exists(a.Binary(win.Root))?"需要修复":win.Running(a)?"正在运行":
                    win.Other(a)?"其他副本在运行":"已安装";
                pair.Value.Text=status+"    ·    "+engine.Current.Installed[a.Id]+(win.AtLogin(a)?"    ·    登录启动":"");
            }
        }
        Grid Manage()
        {
            var g=Frame("我的应用","从这里打开应用，或更改已安装的组件与启动方式。",out var body,out var footer);
            var card=Card(body);
            badges.Clear();
            foreach(var a in catalog.Apps.Where(engine.Has))
            {
                var actions=Row();
                if(a.Id=="pro")
                    Place(actions,Button("试用",()=>Launch(a,"--try"),false,true)).Margin=new Thickness(0,0,7,0);
                var b=Place(actions,Button(a.Id=="pro"?"完整启动":"打开",()=>Launch(a,""),false,true));
                b.ToolTip=a.Id=="pro"?"按 Pro 的设置运行，可能接管任务栏。正在运行时打开设置。":a.Name;
                var row=Item(a,"",actions);
                var label=(TextBlock)((StackPanel)row.Children[1]).Children[1];
                badges[a]=label;
                Line(card,row,84);
            }
            RefreshStatus();
            var names=catalog.Chosen(plan.Group).Where(engine.Has).Select(a=>a.Title).ToArray();
            Setting(Card(body,18),"启动组合",names.Length==0?"选择几款经常一起使用的应用。":string.Join("  ·  ",names),
                Button("设置组合",()=>{plan=engine.Choices();Navigate(Page.Options);},false,true),75);
            Actions(footer,Text("已安装 "+engine.Current.Installed.Count+" 款",13,Muted),Button("添加或移除",Edit),
                names.Length!=0 ? Button("启动组合",StartGroup,true) : Button("启动设置",()=>{plan=engine.Choices();Navigate(Page.Options);},true));
            return g;
        }
        Grid Guide()
        {
            var g=Frame("使用与联动","各应用可以独立运行，以下功能根据安装组合显示。",out var body,out var footer);
            var ids=new HashSet<string>(engine.Current.Installed.Keys);
            var links=catalog.Links.Where(l=>l.Available(ids)).ToArray();
            var card=Card(body);
            foreach(var link in links)Line(card,Two(link.Title,link.Text),59);
            if(links.Length==0)foreach(var a in catalog.Chosen(ids))Line(card,Two(a.Name,a.Hint),74);
            Heading(body,"应用操作");
            var tools=Card(body);
            foreach(var a in catalog.Chosen(ids))
            {
                var buttons=Row();
                void Add(string text,string args)
                {
                    var b=Place(buttons,Button(text,()=>Launch(a,args),false,true));
                    b.Margin=new Thickness(6,0,0,0);
                }
                if (a.Id=="pro")
                {
                    Add("动效预览","--preview"); Add("退出","--quit"); Add("恢复任务栏","--restore");
                }
                else if(a.Id=="files")
                {
                    Add("退出后台","--quit");
                    if(win.OwnsFolders(a))Add("还原资源管理器","--restore-explorer");
                    else Add("打开","");
                }
                else if(a.Id=="notepad") { Add("新建速记","--quick"); Add("今日笔记","--today"); }
                else Add("打开",a.LaunchArgs);
                Setting(tools,a.Name,a.Id=="files"?"在「系统集成」中管理 Win + E。":a.Id=="pro"?"切换试用和完整模式前，请先退出。":"",buttons,58);
            }
            Actions(footer,Text("系统接管和 AI 联动由各应用自行管理。",12.8,Muted),null,Button("返回我的应用",()=>Navigate(Page.Manage),true));
            return g;
        }
        Grid Tools()
        {
            var g=Frame("维护与卸载","修复会使用本机安装包还原程序文件。操作前请保存工作并退出对应应用。",
                out var body,out var footer);
            var card=Card(body);
            foreach(var a in catalog.Apps.Where(engine.Has))
                Setting(card,a.Name,engine.Current.Installed[a.Id],Button("修复",()=>Repair(a.Id),false,true),62);
            Heading(body,"应用中心");
            var sys=Card(body);
            Setting(sys,"安装文件与许可","各自的许可、声明和 Pro 源码随程序保存在本机。",Button("打开目录",()=>RunExternal(win.Root),false,true),70);
            Setting(sys,"卸载全部","保留笔记、草稿、设置和中转站列表。",Button("卸载",Uninstall,false,true,Danger),70);
            Actions(footer,Text("v"+catalog.Version+"    ·    Windows x64",13,Muted),Button("查看发行版",()=>RunExternal(Windows.Url+"/releases/latest")),
                Button("更改安装",Edit,true));
            return g;
        }
    }
}
