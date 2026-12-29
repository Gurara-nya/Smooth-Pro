using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Reflection;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Threading;
using ShapePath = System.Windows.Shapes.Path;

namespace Smooth
{
    internal enum Page { Apps, Options, Review, Progress, Done, Manage, Guide, Tools, Removed }
    internal sealed partial class Center : Visuals
    {
        readonly Engine engine;
        readonly Catalog catalog;
        readonly Windows win;
        readonly Look look;
        internal Plan plan;
        internal Page page;
        internal Grid root;
        Grid main, nav, surface;
        Border status;
        TextBlock statusText;
        readonly DispatcherTimer dismiss=new DispatcherTimer {Interval=TimeSpan.FromSeconds(7)};
        readonly TranslateTransform slide=new TranslateTransform();
        bool inWizard, working;
        TextBlock progressText, percent;
        ScaleTransform progressBar;
        internal Action Close=()=>{};
        public const int Width=900, Height=610;

        internal Center(Engine e,Look theme,bool remove=false)
        {
            engine=e;
            catalog=e.Catalog;
            win=e.Win;
            look=theme;
            plan=e.Choices();
            if(remove) plan.Apps.Clear();
            root=new Grid{Width=Width,Height=Height,UseLayoutRounding=true,SnapsToDevicePixels=true};
            TextOptions.SetTextFormattingMode(root,TextFormattingMode.Ideal);
            TextOptions.SetTextRenderingMode(root,TextRenderingMode.Grayscale);
            root.SetValue(TextBlock.FontFamilyProperty,new FontFamily("Segoe UI Variable Text, Microsoft YaHei UI, Segoe UI"));
            dismiss.Tick+=(s,args)=>HideNotice();
            page=remove&&e.Installed ? Page.Review : (e.Installed&&!engine.Upgrade?Page.Manage:Page.Apps);
            Rebuild();
        }
        void Rebuild()
        {
            Palette(look);
            var old=surface;
            surface=Columns(214,-1);
            var shell=Box(surface,Back,28);
            shell.BorderThickness=new Thickness(1);
            shell.BorderBrush=Dark ? B("#35FFFFFF"):B("#BCFFFFFF");
            Place(surface,Box(null,Rail,0)).CornerRadius=new CornerRadius(27,0,0,27);
            var sidebar=Place(surface,new Grid{Margin=new Thickness(15,26,15,21)});
            var brand=Place(sidebar,Row());
            brand.VerticalAlignment=VerticalAlignment.Top;
            brand.Margin=new Thickness(11,0,0,0);
            Place(brand,Brand(25));
            Place(brand,Text("Smooth Pro",18,Ink,true)).Margin=new Thickness(11,0,0,0);
            nav=Place(sidebar,new Grid{Margin=Gap(70),VerticalAlignment=VerticalAlignment.Top});
            var ribbons=Place(sidebar,new Canvas{IsHitTestVisible=false,Height=105,VerticalAlignment=VerticalAlignment.Bottom,Margin=Gap(0,71)});
            for(int i=0;i<6;i++)
                Place(ribbons,new ShapePath{Data=Geometry.Parse($"M-15,{49+i*5} C44,{106+i*3} 85,{4-i*3} 137,{34+i*6} S180,{85+i*5} 199,{56+i*8}"),
                    Stroke=Accent,Opacity=.14-i*.016,StrokeThickness=1.25});
            var foot=Place(sidebar,Columns(-1,40));
            foot.VerticalAlignment=VerticalAlignment.Bottom;
            var version=Stack();
            Place(version,Text("应用中心",14,Ink,true));
            Place(version,Text("v"+catalog.Version+"   ·   x64",12,Muted)).Margin=Gap(3);
            var release=Place(foot,Tap(version,()=>RunExternal(Windows.Url+"/releases/latest"),"查看 GitHub 发行版",null,11,11,7));
            release.ToolTip="在 GitHub 查看发行版";
            var theme=Place(foot,Tap(Glyph(Dark?"\uE706":"\uE708",17),()=>{ look.dark=!look.dark;Rebuild(); },"切换深浅色",Soft,18),1);
            theme.Width=theme.Height=36;
            theme.ToolTip="切换深浅色";
            main=Place(surface,new Grid{ClipToBounds=true},1);
            // Keep the drag handle independent of scrolling and page changes.
            var chrome=Place(surface,Row(),1);
            chrome.VerticalAlignment=VerticalAlignment.Top;
            chrome.HorizontalAlignment=HorizontalAlignment.Right;
            chrome.Margin=new Thickness(0,13,15,0);
            var min=Place(chrome,Tap(Glyph("\uE921",13,Muted),()=>{var w=Window.GetWindow(root);if(w!=null)w.WindowState=WindowState.Minimized;},"最小化"));
            min.Width=min.Height=34;
            var close=Place(chrome,Tap(Glyph("\uE8BB",13,Muted),()=>{if(!working)Close();},"关闭"));
            close.Width=close.Height=34;
            statusText=Text("",13,Dark?B("#162039"):Brushes.White);
            status=Place(surface,Box(statusText,Dark?B("#E4EBFF"):B("#27334A"),15,19,14),1);
            status.Margin=new Thickness(30,0,30,80);
            status.VerticalAlignment=VerticalAlignment.Bottom;
            status.HorizontalAlignment=HorizontalAlignment.Center;
            status.Opacity=0;
            status.IsHitTestVisible=false;
            if (old!=null)
            {
                var parent=(Border)old.Parent;
                parent.IsHitTestVisible=false;
                Motion.To(parent,UIElement.OpacityProperty,0,20,()=>root.Children.Remove(parent));
                shell.Opacity=0;
                Motion.To(shell,UIElement.OpacityProperty,1,20);
            }
            Place(root,shell);
            Navigate(page,true);
        }
        internal void Navigate(Page next,bool fresh=false)
        {
            if (working && next!=Page.Progress && !fresh) return;
            HideNotice();
            var old=page;
            page=next;
            bool wizard=next<=Page.Done || next==Page.Removed;
            if (fresh || wizard!=inWizard || next==Page.Progress || old==Page.Progress || old==Page.Done)
                Navigation(wizard);
            inWizard=wizard;
            int index=wizard? Math.Min((int)next,2): (int)next-(int)Page.Manage;
            if (fresh) slide.Y=46*index;
            else Motion.To(slide,TranslateTransform.YProperty,index*46,19);
            foreach(Button b in nav.Children.OfType<Button>())
                if(b.Tag is int i)
                {
                    var row=(Grid)((Border)((Grid)b.Content).Children[0]).Child;
                    foreach(var item in row.Children.OfType<TextBlock>()) item.Foreground=i==index?Strong:Muted;
                }
            var content=next switch {
                Page.Apps=>Choose(), Page.Options=>Options(), Page.Review=>Review(),
                Page.Progress=>Progress(), Page.Done=>Done(), Page.Manage=>Manage(),
                Page.Guide=>Guide(), Page.Tools=>Tools(), _=>Removed()
            };
            foreach (var child in main.Children.OfType<Grid>().Where(x=>x.IsHitTestVisible).ToArray())
            {
                child.IsHitTestVisible=false;
                child.IsEnabled=false;
                Motion.To(child,UIElement.OpacityProperty,0,30,()=>main.Children.Remove(child));
                Motion.To(child.RenderTransform,TranslateTransform.YProperty,next<old?9:-9,20);
            }
            var move=new TranslateTransform(0,fresh?0:(next<old?-12:12));
            content.RenderTransform=move;
            content.Opacity=fresh?1:0;
            Place(main,content);
            if(!fresh)
            {
                Motion.To(content,UIElement.OpacityProperty,1,21);
                Motion.To(move,TranslateTransform.YProperty,0,19);
            }
        }
        void Navigation(bool wizard)
        {
            nav.Children.Clear();
            Place(nav,Text(wizard?(page==Page.Done||page==Page.Removed?"操作完成":engine.Installed?"更改安装":"安装向导"):"管理",12,Muted,true)).Margin=new Thickness(12,0,0,12);
            ((FrameworkElement)nav.Children[0]).VerticalAlignment=VerticalAlignment.Top;
            var marker=Place(nav,Box(null,Tinted,12));
            marker.RenderTransform=slide;
            marker.Margin=Gap(31);
            marker.Height=41;
            marker.VerticalAlignment=VerticalAlignment.Top;
            var items=wizard?new[]{"选择应用","启动与入口","确认安装"}:new[]{"我的应用","使用与联动","维护与卸载"};
            if(wizard && engine.Installed)items[2]="确认更改";
            if(page==Page.Done)items[2]="应用已就绪";
            if(page==Page.Removed)items[2]="已卸载";
            string[] glyphs=wizard?new[]{"\uE71D","\uE768","\uE73A"}:new[]{"\uE71D","\uE71B","\uE713"};
            for(int i=0;i<items.Length;i++)
            {
                int key=i;
                var row=Columns(36,-1);
                Place(row,Glyph(glyphs[i],16,Muted));
                Place(row,Text(items[i],14,Muted),1).Margin=new Thickness(4,0,0,0);
                var b=Place(nav,Tap(row,()=>{
                    if (wizard && key>0 && !plan.Apps.Any() && !engine.Installed) { Notice("请至少选择一个应用。");return; }
                    Navigate((Page)(wizard?key:key+(int)Page.Manage));
                },items[i],null,12,7));
                b.Tag=key;
                b.Margin=Gap(31+46*i);
                b.Height=41;
                b.VerticalAlignment=VerticalAlignment.Top;
                b.IsEnabled=page!=Page.Progress && page!=Page.Done && page!=Page.Removed;
            }
            if(wizard && engine.Installed && page!=Page.Progress && page!=Page.Done)
            {
                var cancel=Place(nav,Tap(Text("   ‹   返回应用中心",13,Strong),()=>{ plan=engine.Choices(); Navigate(Page.Manage); },"返回应用中心"));
                cancel.Height=36;
                cancel.Margin=Gap(186);
                cancel.VerticalAlignment=VerticalAlignment.Top;
            }
        }
        void HideNotice() { dismiss.Stop(); if(status!=null)Motion.To(status,UIElement.OpacityProperty,0,26); }
        void Notice(string text)
        {
            statusText.Text=text;
            Motion.To(status,UIElement.OpacityProperty,1,26);
            dismiss.Stop(); dismiss.Start();
        }
        void RunExternal(string target)
        {
            try { Process.Start(new ProcessStartInfo(target){UseShellExecute=true})?.Dispose(); }
            catch(Exception e) { Notice(e.Message); }
        }
        internal void Escape()
        {
            if(working)return;
            if(page==Page.Options || page==Page.Review) Navigate(Page.Apps);
            else if(engine.Installed && page!=Page.Manage) { plan=engine.Choices();Navigate(Page.Manage); }
            else Close();
        }

        [STAThread]
        public static int Main(string[] args)
        {
            using var mutex=new Mutex(true,@"Local\SmoothPro.Center.v1",out bool first);
            if(!first) { MessageBox.Show("应用中心已在运行，请切换到现有窗口。","Smooth Pro"); return 0; }
            try
            {
                var app=new Application();
                var core=new Engine(Catalog.Load(),new Windows(),Assembly.GetExecutingAssembly().Location);
                var ui=new Center(core,Look.Read(),args.Contains("--uninstall"));
                var work=SystemParameters.WorkArea;
                double scale=Math.Min(1,Math.Min(work.Width/(Width+44),work.Height/(Height+44)));
                var outer=new Grid{Width=Width+40,Height=Height+40};
                var shadow=Place(outer,Box(null,ui.Back,28));
                shadow.Margin=new Thickness(20);
                shadow.Effect=new DropShadowEffect{BlurRadius=28,ShadowDepth=6,Opacity=.26,Direction=268,Color=C("#101933")};
                Place(outer,ui.root);
                var window=new Window{
                    WindowStyle=WindowStyle.None,ResizeMode=ResizeMode.NoResize,
                    Background=Brushes.Transparent,AllowsTransparency=true,
                    Title="Smooth Pro · 应用中心",WindowStartupLocation=WindowStartupLocation.CenterScreen,
                    Width=(Width+40)*scale,Height=(Height+40)*scale,
                    Content=new Viewbox{Stretch=Stretch.Uniform,Child=outer}
                };
                ui.Close=window.Close;
                window.Closing+=(s,e)=>{e.Cancel=ui.working;};
                window.Activated+=(s,e)=>ui.RefreshStatus();
                window.KeyDown+=(s,e)=>{if(e.Key==Key.Escape)ui.Escape();};
                window.MouseLeftButtonDown+=(s,e)=>{if(e.GetPosition(ui.root).Y<74 && e.ButtonState==MouseButtonState.Pressed)window.DragMove();};
                return app.Run(window);
            }
            catch(Exception e) {MessageBox.Show(e.Message,"Smooth Pro",MessageBoxButton.OK,MessageBoxImage.Error);return 1;}
        }
    }
}
