//! An isolated sample using the real pill and home surface. No Explorer hooks or desktop actions.
use crate::overlay::{bar_slide, bar_times};
use crate::state::{Tab, What};
use crate::surface::{Cx, Surface};
use crate::ui::Ctx;
use crate::{render, views};
use smooth_compose::parts::Lens;
use smooth_compose::play::Carrier;
use smooth_compose::{Align, Backdrop, Bitmap, Gfx, GlassStyle, TextStyle};
use smooth_core::color::rgb;
use smooth_core::config::{BarPace, Island};
use smooth_core::i18n;
use smooth_core::rect;
use smooth_motion::{Motion, Style};
use smooth_platform::util;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

const W: f32 = 760.0;
const OPTION_W: f32 = 138.0;
const OPTIONS_X: f32 = (W - 4.0 * OPTION_W) / 2.0;
const OPTIONS_Y: f32 = 104.0;

unsafe extern "system" fn preview_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_DESTROY {
            PostQuitMessage(0);
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

pub fn run(bar: bool) -> Result<()> {
    let height_dip = if bar { 290.0 } else { 660.0 };
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        let hi = GetModuleHandleW(None)?;
        let class = w!("SmoothProPreview");
        let wc = WNDCLASSW { lpfnWndProc: Some(preview_proc), hInstance: hi.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_HAND)?, ..Default::default() };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as _), Default::default())?;
        let (sw, sh) = (area.right - area.left, area.bottom - area.top);
        let k = (GetDpiForSystem() as f32 / 96.0).min(sw as f32 / (W + 60.0)).min(sh as f32 / (height_dip + 110.0));
        let (width, height) = ((W * k).ceil() as i32, (height_dip * k).ceil() as i32);
        let mut r = RECT { right: width, bottom: height, ..Default::default() };
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        AdjustWindowRectEx(&mut r, style, false, WS_EX_NOREDIRECTIONBITMAP)?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, class, w!("Smooth Pro"), style, area.left + (sw - w) / 2, area.top + (sh - h) / 2, w, h, None, None, Some(hi.into()), None)?;
        let gfx = Gfx::new()?;
        gfx.shared.set_locale(i18n::tag());
        let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
        let root = gfx.compositor.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let background = gfx.layer()?;
        background.paint(W, height_dip, k, |p| {
            p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x121929)), (0.52, rgb(0x293b63)), (1.0, rgb(0x555584))], false);
            for (x, y, r, col) in [(740.0, height_dip * 0.72, 350.0, 0x6e74cd), (50.0, height_dip + 20.0, 360.0, 0x359a9b)] {
                for n in (1..=80).rev() {
                    p.circle(x, y, r * n as f32 / 80.0, rgb(col).alpha(0.009));
                }
            }
        })?;
        root.Children()?.InsertAtTop(&background.visual)?;
        let header = gfx.layer()?;
        root.Children()?.InsertAtTop(&header.visual)?;
        let look = util::system_look();
        let mut st = render::demo(true, None, Some(rgb(0x9adbf9)));
        let zh = i18n::language_code().starts_with("zh");
        if zh {
            for (todo, text) in st.todos.iter_mut().zip(["整理今天的照片", "给绿植浇水", "预订周末的车票"]) {
                todo.text = text.into();
            }
        }
        st.cfg.home.calendar = false;
        st.tab = Tab::Todo;
        st.shot = None;
        st.code = None;
        if bar {
            st.tasks.truncate(4);
            for t in &st.tasks {
                let b = crate::icons::load(&t.id, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
                st.icons.borrow_mut().insert(t.id.clone(), b);
            }
        }
        let lens = Lens::new(&gfx)?;
        let ctx = Ctx { apps: 6, monitor: 1, w: W, h: height_dip - 120.0 };
        let mut cx = Cx { gfx: &gfx, st: &st, ctx, scale: k, lens: &lens, motion: Motion { style: Style::Pro, reduced: !look.animations, ..Default::default() } };
        let backdrop = if look.transparency { Backdrop::Wallpaper(background.brush().cast()?) } else { Backdrop::Solid };
        let glass = GlassStyle::new(&gfx, backdrop, k, 0.64)?;
        let place = |what: &What| {
            let (w, h) = views::size(&st, &gfx.shared, ctx, what);
            rect((W - w) * 0.5, height_dip - if bar { 8.0 } else { 34.0 } - h, w, h)
        };
        let pill = What::Island(Island::Pill);
        let mut s = Surface::new(&cx, &glass, (width as f32, height as f32), &pill, place(&pill), (0.5, 1.0))?;
        let mut sample = Vec::new();
        let mut index = 0;
        if bar {
            let mut side = [place(&pill).x, place(&pill).right()];
            for (which, island) in [(0, Island::Cpu), (1, Island::Apps)] {
                let what = What::Island(island);
                let mut r = place(&what);
                r.y = place(&pill).cy() - r.h * 0.5;
                r.x = if which == 0 { side[0] - 8.0 - r.w } else { side[1] + 8.0 };
                if r.x < 4.0 || r.right() > W - 4.0 {
                    continue;
                }
                side[which] = if which == 0 { r.x } else { r.right() };
                let island = Surface::new(&cx, &glass, (width as f32, height as f32), &what, r, (0.5, 1.0))?;
                let carrier = Carrier::new(&gfx, &island.glass, 54.0 * k, false, false)?;
                root.Children()?.InsertAtTop(&carrier.visual)?;
                island.glass.show()?;
                sample.push((carrier, Some(island), (r.cx() - W / 2.0).abs()));
            }
            let center = Carrier::new(&gfx, &s.glass, 54.0 * k, false, false)?;
            root.Children()?.InsertAtTop(&center.visual)?;
            sample.push((center, None, 0.0));
        } else {
            root.Children()?.InsertAtTop(&s.glass.root)?;
        }
        s.glass.show()?;
        let label = |mode: Style, index: usize| -> Result<()> {
            if bar {
                let (title, labels) = views::settings::bar_labels();
                SetWindowTextW(hwnd, &HSTRING::from(format!("Smooth Pro  ·  {title}  /  {}", labels[index])))?;
                return header.paint(W, 185.0, k, |p| {
                    let text = |s: &str, r, size, weight, color| p.text(s, r, TextStyle { size, weight, align: Align::Center, color: rgb(color), wrap: false });
                    text(title, rect(0.0, 20.0, W, 32.0), 22.0, 600, 0xf2f7ff);
                    let help = match (look.animations, zh) {
                        (false, _) => i18n::tr("Animation effects are switched off in Windows, so everything appears at once here too."),
                        (_, true) => "按 1–4 切换预设，单击或按空格反向  ·  出现 / 收起时间  ·  Esc 退出",
                        _ => "1–4 to compare, click or Space to reverse  ·  Show / hide time  ·  Esc to exit",
                    };
                    text(help, rect(0.0, 55.0, W, 24.0), 13.5, 400, 0xc5d8f3);
                    for (i, &pace) in BarPace::ALL.iter().enumerate() {
                        let x = OPTIONS_X + OPTION_W * i as f32;
                        let r = rect(x + 3.0, OPTIONS_Y, OPTION_W - 6.0, 62.0);
                        p.fill(r, 15.0, rgb(0x95d9ff).alpha(if index == i { 0.25 } else { 0.06 }));
                        if i == index {
                            p.stroke(r, 15.0, 1.0, rgb(0xace3ff).alpha(0.83));
                        }
                        text(&format!("{}  {}", i + 1, labels[i]), rect(x, OPTIONS_Y + 7.0, OPTION_W, 23.0), 14.5, 600, 0xf5f9ff);
                        let (a, b) = bar_times(pace);
                        text(&format!("{a} / {b} ms"), rect(x, OPTIONS_Y + 31.0, OPTION_W, 22.0), 12.0, 400, 0xcbe0f5);
                    }
                });
            }
            let name = match mode {
                Style::Pro => "Pro",
                Style::Springy => i18n::tr("Springy"),
                Style::Calm => i18n::tr("Calm"),
            };
            SetWindowTextW(hwnd, &HSTRING::from(format!("Smooth Pro  ·  {}  /  {name}", i18n::tr("Motion"))))?;
            header.paint(W, 104.0, k, |p| {
                let line = |text: &str, y, size, weight, color| p.text(text, rect(12.0, y, W - 24.0, 32.0), TextStyle { size, weight, align: Align::Center, color: rgb(color), wrap: false });
                let title = if zh { "动效预览" } else { "Motion preview" };
                line(&format!("{title}   /   {name}"), 22.0, 21.0, 600, 0xf2f7ff);
                let help = match (look.animations, zh) {
                    (false, _) => i18n::tr("Animation effects are switched off in Windows, so everything appears at once here too."),
                    (_, true) => "单击或按空格展开与收起   ·   按 1 / 2 / 3 对比动效   ·   Esc 退出预览",
                    _ => "Click or Space to toggle   ·   1 / 2 / 3 to compare motion   ·   Esc to exit preview",
                };
                line(help, 55.0, 14.0, 400, 0xc5d8f3);
            })
        };
        label(cx.motion.style, index)?;
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let mut open = false;
        let mut hovering = false;
        let mut msg = MSG::default();
        // One automatic opening. A manual interaction always wins.
        let mut first = SetTimer(Some(hwnd), 1, 450, None) != 0;
        while IsWindow(Some(hwnd)).as_bool() && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd == hwnd {
                let key = if msg.message == WM_KEYDOWN { msg.wParam.0 } else { 0 };
                let timer = msg.message == WM_TIMER;
                if key != 0 && (msg.lParam.0 & (1 << 30)) != 0 {
                    continue;
                }
                if key == 27 {
                    break;
                }
                if timer && matches!(msg.wParam.0, 1 | 2) {
                    let _ = KillTimer(Some(hwnd), msg.wParam.0);
                    s.tick(Instant::now());
                }
                if bar {
                    let x = (msg.lParam.0 & 0xffff) as f32 / k;
                    let y = ((msg.lParam.0 >> 16) & 0xffff) as f32 / k;
                    if msg.message == WM_MOUSEMOVE && !cx.motion.reduced {
                        let apps = sample.iter().filter_map(|(_, surface, _)| surface.as_ref()).find(|s| s.what == What::Island(Island::Apps));
                        let hit = apps.filter(|s| open && s.rect.contains(x, y));
                        if let Some(s) = hit {
                            lens.follow((x - s.rect.x) * k, cx.motion.lens())?;
                        }
                        if hovering != hit.is_some() {
                            hovering = hit.is_some();
                            lens.strength(if hovering { 1.0 } else { 0.0 }, cx.motion.popover())?;
                        }
                    }
                    let option = if (49..=52).contains(&key) {
                        Some(key - 49)
                    } else if msg.message == WM_LBUTTONDOWN && (OPTIONS_X..OPTIONS_X + 4.0 * OPTION_W).contains(&x) && (OPTIONS_Y..OPTIONS_Y + 62.0).contains(&y) {
                        Some(((x - OPTIONS_X) / OPTION_W) as usize)
                    } else {
                        None
                    };
                    if key == 32 || msg.message == WM_LBUTTONDOWN || (timer && msg.wParam.0 == 1 && first) || option.is_some() {
                        first = false;
                        if let Some(i) = option {
                            index = i;
                            label(cx.motion.style, index)?;
                        }
                        open = !open;
                        let now = Instant::now();
                        if !open && hovering {
                            hovering = false;
                            lens.strength(0.0, cx.motion.popover())?;
                        }
                        let pace = BarPace::ALL[index];
                        for (carrier, island, far) in &sample {
                            let (spring, duration) = bar_slide(pace, open, *far, cx.motion);
                            if let Some(apps) = island.as_ref().filter(|a| a.what == What::Island(Island::Apps)) {
                                if open && carrier.hidden(now) && pace != BarPace::Efficient {
                                    apps.page.ripple(0.0, k, spring, duration)?;
                                }
                            }
                            carrier.slide(open, spring, now)?;
                        }
                        continue;
                    }
                } else if key == 32 || msg.message == WM_LBUTTONDOWN || (timer && msg.wParam.0 == 1 && first) || (49..=51).contains(&key) {
                    first = false;
                    if (49..=51).contains(&key) {
                        cx.motion.style = [Style::Pro, Style::Springy, Style::Calm][key - 49];
                        label(cx.motion.style, index)?;
                        s.glass.style(&glass, &st.pal, cx.motion.pro(), None, cx.motion.repaint())?;
                    }
                    open = !open;
                    let what = if open { &What::Home } else { &pill };
                    s.update(&cx, what, place(what), views::topic::ALL, if open { cx.motion.panel() } else { cx.motion.retreat() })?;
                    SetTimer(Some(hwnd), 2, 250, None);
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
        Ok(())
    }
}
