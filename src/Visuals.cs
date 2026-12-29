using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Shapes;
using Microsoft.Win32;
using ShapePath = System.Windows.Shapes.Path;
using Disk = System.IO.Path;

namespace Smooth
{
    // A target may be changed at any time, including half-way through a frame.
    internal static class Motion
    {
        sealed class Spring
        {
            internal DependencyObject Owner;
            internal DependencyProperty Property;
            internal double Speed, Goal, K;
            internal Action Done;
        }
        internal static bool Off;
        internal static double Rate=1;
        static readonly List<Spring> active=new List<Spring>();
        static readonly Stopwatch watch=new Stopwatch();
        internal static void To(DependencyObject owner,DependencyProperty property,double goal,double k=19,Action done=null)
        {
            var s=active.Find(x=>x.Owner==owner && x.Property==property);
            if (Off)
            {
                if(s!=null) active.Remove(s);
                owner.SetValue(property,goal);
                done?.Invoke();
                return;
            }
            if(s==null)
            {
                s=new Spring{Owner=owner,Property=property};
                if(active.Count==0) { watch.Restart(); CompositionTarget.Rendering+=Step; }
                active.Add(s);
            }
            s.Goal=goal;
            s.K=k*Rate;
            s.Done=done;
        }
        static void Step(object sender,EventArgs args)
        {
            double dt=Math.Min(0.033,watch.Elapsed.TotalSeconds);
            watch.Restart();
            foreach(var s in active.ToArray())
            {
                double x=(double)s.Owner.GetValue(s.Property)-s.Goal;
                double c=s.Speed+s.K*x;
                double decay=Math.Exp(-s.K*dt);
                double next=(x+c*dt)*decay;
                s.Speed=(s.Speed-c*s.K*dt)*decay;
                bool end=Math.Abs(next)<0.0008 && Math.Abs(s.Speed)<0.015;
                double value=s.Goal+next;
                if(s.Property==UIElement.OpacityProperty || s.Property==Brush.OpacityProperty)
                    value=Math.Max(0,Math.Min(1,value));
                s.Owner.SetValue(s.Property,end ? s.Goal : value);
                if(end) { active.Remove(s); s.Done?.Invoke(); }
            }
            if(active.Count==0) { CompositionTarget.Rendering-=Step; watch.Stop(); }
        }
    }

    public sealed class Look
    {
        public bool dark {get;set;}
        public bool reduced {get;set;}
        public string accent {get;set;}
        public string speed {get;set;}
        public static Look Read()
        {
            try
            {
                var home=Environment.GetEnvironmentVariable("SMOOTH_PRO_HOME");
                if (string.IsNullOrEmpty(home) || !Disk.IsPathRooted(home))
                    home=Disk.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Smooth Pro");
                var f=Disk.Combine(home,"look.json");
                if (File.Exists(f) && new FileInfo(f).Length<65536)
                    return new JavaScriptSerializer().Deserialize<Look>(File.ReadAllText(f)) ?? new Look();
            }
            catch(Exception) { }
            return new Look { dark=Equals(Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize","AppsUseLightTheme",1),0) };
        }
    }

    internal sealed class TapButton : Button
    {
        internal ScaleTransform PressScale;
        protected override void OnPropertyChanged(DependencyPropertyChangedEventArgs e)
        {
            base.OnPropertyChanged(e);
            if(e.Property!=IsPressedProperty || PressScale==null)return;
            var target=IsPressed ? (ActualWidth>200?.992:.963) : 1;
            Motion.To(PressScale,ScaleTransform.ScaleXProperty,target,35);
            Motion.To(PressScale,ScaleTransform.ScaleYProperty,target,35);
        }
    }
    internal class Visuals
    {
        internal bool Dark;
        internal Brush Ink, Muted, Accent, Strong, Contrast, Panel, Rule, Soft, Tinted, Rail, Back, Dim, Danger;
        static readonly ControlTemplate template=ButtonTemplate();
        static ControlTemplate ButtonTemplate()
        {
            var visual=new FrameworkElementFactory(typeof(ContentPresenter));
            visual.SetValue(ContentPresenter.HorizontalAlignmentProperty,HorizontalAlignment.Stretch);
            visual.SetValue(ContentPresenter.VerticalAlignmentProperty,VerticalAlignment.Stretch);
            return new ControlTemplate(typeof(Button)){VisualTree=visual};
        }
        internal static Color C(string hex) => (Color)ColorConverter.ConvertFromString(hex);
        internal static SolidColorBrush B(string hex) => new SolidColorBrush(C(hex));
        static Brush Alpha(Brush b,double amount) => new SolidColorBrush(((SolidColorBrush)b).Color){Opacity=amount};
        internal static LinearGradientBrush Blend(string a,string b,double angle=30) => new LinearGradientBrush(C(a),C(b),angle);
        protected void Palette(Look look)
        {
            Dark=look.dark;
            Motion.Off=look.reduced || !SystemParameters.ClientAreaAnimation;
            Motion.Rate=look.speed=="relaxed" ? 0.82 : look.speed=="snappy" ? 1.2 : 1;
            Ink=B(Dark?"#F5F6FC":"#1D2434");
            Muted=B(Dark?"#BEC3D3":"#586477");
            var tone=B(Dark?"#86ABFF":"#3679EC");
            if(look.accent!=null && System.Text.RegularExpressions.Regex.IsMatch(look.accent,"^#[a-fA-F0-9]{6}$"))
                tone=B(look.accent);
            var v=tone.Color;
            double light=(v.R*299+v.G*587+v.B*114)/255000.0;
            if (Dark && light<.6)
                tone=new SolidColorBrush(Color.FromRgb((byte)(100+v.R*.6),(byte)(100+v.G*.6),(byte)(100+v.B*.6)));
            if(!Dark && light>.7)
                tone=new SolidColorBrush(Color.FromRgb((byte)(v.R*.71),(byte)(v.G*.71),(byte)(v.B*.71)));
            Accent=tone;
            Strong=Dark ? tone : new SolidColorBrush(Color.FromRgb((byte)(tone.Color.R*.76),(byte)(tone.Color.G*.76),(byte)(tone.Color.B*.84)));
            Contrast=B(Dark || (!Dark && light>.58 && light<.7)?"#0C172F":"#FFFFFF");
            Panel=B(Dark?"#14FFFFFF":"#CFFFFFFF");
            Soft=B(Dark?"#1EFFFFFF":"#0E1D3156");
            Rule=B(Dark?"#20FFFFFF":"#17182A46");
            Tinted=Alpha(Accent,Dark?.22:.135);
            Dim=B(Dark?"#73FFFFFF":"#66313A4F");
            Danger=B(Dark?"#FFA198":"#B43234");
            var bg=Blend(Dark?"#1B2133":"#E7F0FF",Dark?"#322A39":"#F4EFF9",24);
            bg.GradientStops.Add(new GradientStop(C(Dark?"#242636":"#F1F4FA"),.53));
            Back=bg;
            Rail=Dark?Blend("#40212A43","#15171D38",72):Blend("#1A9CC4FA","#1997A6E8",79);
        }

        internal static T Place<T>(Panel parent,T child,int column=0,int row=0) where T:UIElement
        {
            Grid.SetColumn(child,column);
            Grid.SetRow(child,row);
            parent.Children.Add(child);
            return child;
        }
        // Column width 0 means auto, negative means stretch.
        internal static Grid Columns(params double[] widths)
        {
            var g=new Grid();
            foreach(double n in widths)
                g.ColumnDefinitions.Add(new ColumnDefinition{ Width=n==0?GridLength.Auto:n>0?new GridLength(n):new GridLength(-n,GridUnitType.Star) });
            return g;
        }
        internal static StackPanel Row() => new StackPanel{Orientation=Orientation.Horizontal,VerticalAlignment=VerticalAlignment.Center};
        internal static StackPanel Stack() => new StackPanel{VerticalAlignment=VerticalAlignment.Center};
        internal static Thickness Gap(double top=0,double bottom=0) => new Thickness(0,top,0,bottom);
        internal TextBlock Text(string value,double size=14,Brush color=null,bool bold=false)
        {
            return new TextBlock{Text=value,FontSize=size,FontWeight=bold?FontWeights.SemiBold:FontWeights.Normal,
                Foreground=color??Ink,VerticalAlignment=VerticalAlignment.Center,TextWrapping=TextWrapping.Wrap};
        }
        internal TextBlock Glyph(string glyph,double size=16,Brush color=null)
        {
            var g=Text(glyph,size,color);
            g.FontFamily=new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets");
            g.HorizontalAlignment=HorizontalAlignment.Center;
            g.TextWrapping=TextWrapping.NoWrap;
            return g;
        }
        internal static Border Box(UIElement child,Brush fill,double radius=16,double x=0,double y=0)
            => new Border{Child=child,Background=fill,CornerRadius=new CornerRadius(radius),Padding=new Thickness(x,y,x,y)};
        internal Button Tap(UIElement item,Action action,string name,Brush fill=null,double radius=11,double x=0,double y=0)
        {
            var content=new Grid();
            var body=Place(content,Box(item,fill??Brushes.Transparent,radius,x,y));
            var hover=Place(content,Box(null,Dark?B("#20FFFFFF"):B("#160D2F6B"),radius));
            hover.Opacity=0;
            hover.IsHitTestVisible=false;
            var focus=Place(content,Box(null,null,radius));
            focus.IsHitTestVisible=false;
            focus.BorderBrush=Accent;
            focus.BorderThickness=new Thickness(1.6);
            focus.Opacity=0;
            var scale=new ScaleTransform();
            content.RenderTransform=scale;
            content.RenderTransformOrigin=new Point(.5,.5);
            var b=new TapButton{Content=content,Template=template,PressScale=scale,Cursor=System.Windows.Input.Cursors.Hand,FocusVisualStyle=null};
            AutomationProperties.SetName(b,name);
            b.Click+=(s,e)=>action();
            b.MouseEnter+=(s,e)=>Motion.To(hover,UIElement.OpacityProperty,1,29);
            b.MouseLeave+=(s,e)=>Motion.To(hover,UIElement.OpacityProperty,0,24);
            b.IsKeyboardFocusedChanged+=(s,e)=>Motion.To(focus,UIElement.OpacityProperty,b.IsKeyboardFocused?1:0);
            b.IsEnabledChanged+=(s,e)=>Motion.To(content,UIElement.OpacityProperty,b.IsEnabled?1:.38);
            return b;
        }
        internal Button Button(string label,Action click,bool primary=false,bool small=false,Brush color=null)
        {
            var text=Text(label,small?13:14,color??(primary?Contrast:Ink),true);
            text.HorizontalAlignment=HorizontalAlignment.Center;
            text.TextWrapping=TextWrapping.NoWrap;
            var b=Tap(text,click,label,primary?Accent:Soft,small?10:12,small?15:21);
            b.Height=small?33:41;
            b.MinWidth=small?64:90;
            b.VerticalAlignment=VerticalAlignment.Center;
            return b;
        }
        internal Button Switch(string name,bool initial,Action<bool> changed,out Action<bool> set)
        {
            var g=new Grid{Width=43,Height=24};
            Place(g,Box(null,Dark?B("#32FFFFFF"):B("#24223650"),12));
            var on=Place(g,Box(null,Accent,12));
            var x=new TranslateTransform(initial?19:0,0);
            var thumb=Place(g,new Ellipse{Width=16,Height=16,HorizontalAlignment=HorizontalAlignment.Left,
                Margin=new Thickness(4,0,0,0),Fill=Dark?B("#131727"):Brushes.White,RenderTransform=x});
            thumb.Effect=new DropShadowEffect{BlurRadius=3,ShadowDepth=1,Direction=270,Opacity=.2};
            on.Opacity=initial?1:0;
            bool value=initial;
            Button b=null;
            void Set(bool next)
            {
                value=next;
                AutomationProperties.SetHelpText(b,value?"已开启":"已关闭");
                Motion.To(x,TranslateTransform.XProperty,value?19:0,28);
                Motion.To(on,UIElement.OpacityProperty,value?1:0,26);
            }
            b=Tap(g,()=>{ Set(!value); changed(value); },name,null,16,5,6);
            b.VerticalAlignment=VerticalAlignment.Center;
            AutomationProperties.SetHelpText(b,value?"已开启":"已关闭");
            set=Set;
            return b;
        }
        internal Grid Brand(double size)
        {
            var g=new Grid{Width=size,Height=size};
            for(int i=0;i<4;i++)
            {
                var dot=Box(null,i==1||i==2?Alpha(Accent,.52):Accent,size*.17);
                dot.Width=dot.Height=size*.451;
                dot.HorizontalAlignment=i%2==0?HorizontalAlignment.Left:HorizontalAlignment.Right;
                dot.VerticalAlignment=i<2?VerticalAlignment.Top:VerticalAlignment.Bottom;
                Place(g,dot);
            }
            return g;
        }
        internal Border Icon(Component a)
        {
            var g=new Grid{Width=44,Height=44};
            string path=a.Icon switch {
                "desktop"=>"M5,5 H19 Q21,5 21,7 V15 Q21,17 19,17 H5 Q3,17 3,15 V7 Q3,5 5,5 M12,17 V20 M8,20 H16 M9,13.5 H15",
                "note"=>"M15,4 H6 Q4,4 4,6 V18 Q4,20 6,20 H17 Q19,20 19,18 V13 M9,15 L10,11 L18,3 Q19.5,1.5 21,3 Q22.5,4.5 21,6 L13,14 Z M16,5 L19,8",
                "folder"=>"M3,8 V6 Q3,4 5,4 H9 L11,6 H19 Q21,6 21,8 V10 M3,9 H20 Q22,9 21.5,11 L20,18 Q19.8,19 18,19 H5 Q3,19 3,17 Z",
                _=>"M4,4 H10 V10 H4 Z M14,4 H20 V10 H14 Z M4,14 H10 V20 H4 Z M14,14 H20 V20 H14 Z"
            };
            var canvas=Place(g,new Canvas{Width=24,Height=24});
            Place(canvas,new ShapePath{Data=Geometry.Parse(path),Stroke=Brushes.White,StrokeThickness=1.65,
                StrokeLineJoin=PenLineJoin.Round,StrokeStartLineCap=PenLineCap.Round,StrokeEndLineCap=PenLineCap.Round});
            var baseColor=C(a.Color);
            var top=Color.Add(Color.Multiply(baseColor,.68f),Color.Multiply(Colors.White,.32f));
            var tile=Box(g,new LinearGradientBrush(top,baseColor,63),13);
            tile.VerticalAlignment=VerticalAlignment.Center;
            tile.HorizontalAlignment=HorizontalAlignment.Left;
            return tile;
        }
    }
}
