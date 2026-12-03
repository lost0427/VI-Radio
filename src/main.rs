#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod desktop;

use gpui_kit::{prelude::*, *};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::{HWND, RECT};

const NAMES: [&str; 5] = [
    "自由灵魂经典",
    "情感 98.3",
    "闪电FM",
    "佛罗里达蓝调",
    "蜂蜜电台",
];
const COVERS: [&[u8]; 5] = [
    include_bytes!("../assets/covers/liberty.png"),
    include_bytes!("../assets/covers/emotion.png"),
    include_bytes!("../assets/covers/flash.png"),
    include_bytes!("../assets/covers/blues.png"),
    include_bytes!("../assets/covers/honey.png"),
];
const MODES: [&str; 3] = ["电脑", "电台", "点播"];
const CONTROLS: [&str; 8] = [
    "设置",
    "Wi-Fi",
    "蓝牙",
    "飞行模式",
    "节能模式",
    "夜间模式",
    "勿扰模式",
    "静音",
];
const ICONS: [&str; 8] = ["⚙", "◉", "ᛒ", "✈", "♧", "☾", "◐", "♪"];

struct Overlay {
    focus: FocusHandle,
    visible: bool,
    previous: HWND,
    area: RECT,
    background: Option<Arc<RenderImage>>,
    covers: Vec<Arc<RenderImage>>,
    mode: usize,
    selected: [usize; 3],
    status_page: usize,
    message: String,
    moved: Instant,
    direction: f32,
}

fn artwork(bytes: &[u8]) -> Arc<RenderImage> {
    let mut im = image::load_from_memory(bytes)
        .expect("station artwork")
        .into_rgba8();
    for pixel in im.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(im)]))
}

impl Overlay {
    fn open(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let owner = desktop::foreground();
        let area = desktop::monitor(owner);
        let background = desktop::backdrop(area, 16.);
        let hwnd = desktop::hwnd(window);
        let mut message = String::new();
        match desktop::install(hwnd, "alt-shift-r") {
            Ok(rx) => cx
                .spawn_in(window, async move |view, cx| {
                    while rx.recv().await.is_ok() {
                        if view
                            .update_in(cx, |view, window, cx| view.toggle(window, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach(),
            Err(e) => message = format!("全局快捷键注册失败 · {e}"),
        }
        desktop::show(hwnd, area);
        window.set_window_title("VI-Radio");
        window.focus(&focus, cx);
        Self {
            focus,
            visible: true,
            previous: owner,
            area,
            background,
            covers: COVERS.iter().map(|b| artwork(b)).collect(),
            mode: 1,
            selected: [0, 2, 0],
            status_page: 0,
            message,
            moved: Instant::now(),
            direction: 0.,
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let w = desktop::hwnd(window);
        if self.visible {
            desktop::hide(w, self.previous);
            if let Some(bg) = self.background.take() {
                cx.drop_image(bg, Some(window));
            }
        } else {
            self.previous = desktop::foreground();
            self.area = desktop::monitor(self.previous);
            self.background = desktop::backdrop(self.area, 16.);
            desktop::show(w, self.area);
            window.focus(&self.focus, cx);
        }
        self.visible = !self.visible;
        cx.notify();
    }

    fn count(&self) -> usize {
        [CONTROLS.len(), self.covers.len(), 0][self.mode]
    }

    fn step(&mut self, delta: isize) {
        let n = self.count();
        if n > 0 {
            self.selected[self.mode] =
                (self.selected[self.mode] as isize + delta).rem_euclid(n as isize) as usize;
            self.direction = delta.signum() as f32;
            self.moved = Instant::now();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.toggle(window, cx),
            "up" => self.mode = (self.mode + 2) % 3,
            "down" => self.mode = (self.mode + 1) % 3,
            "left" => self.step(-1),
            "right" => self.step(1),
            "tab" => self.status_page = (self.status_page + 1) % 3,
            _ => return,
        }
        cx.notify();
    }
}

// Draw the thin dark outline used for small HUD lettering on bright desktops.
fn caption(text: impl Into<String>, size: f32) -> Div {
    let text = SharedString::from(text.into());
    let mut line = div()
        .relative()
        .text_size(px(size))
        .line_height(px(size * 1.22))
        .font_weight(FontWeight::BOLD)
        .whitespace_nowrap();
    for (x, y) in [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)] {
        line = line.child(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .text_color(rgb(0x191820))
                .child(text.clone()),
        );
    }
    line.child(div().relative().child(text))
}

fn panel(x: f32, y: f32, w: f32, h: f32, s: f32) -> Div {
    div()
        .absolute()
        .left(px(x * s))
        .top(px(y * s))
        .w(px(w * s))
        .h(px(h * s))
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let s = (f32::from(view.width) / 1920.)
            .min(f32::from(view.height) / 1080.)
            .max(0.1);
        let width = f32::from(view.width) / s;
        let mid = width / 2.;
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font_family("Microsoft YaHei UI")
            .text_color(rgb(0xffffff))
            .on_key_down(cx.listener(Self::key));
        if let Some(bg) = &self.background {
            root = root.child(
                img(bg.clone())
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            );
        }
        root = root.child(
            div()
                .absolute()
                .size_full()
                .bg(rgba(0x100d1828))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|v, _, w, cx| v.toggle(w, cx)),
                ),
        );
        let mut modes = panel(mid - 476., 28., 130., 126., s)
            .flex()
            .flex_col()
            .justify_between()
            .items_end();
        for (i, name) in MODES.iter().enumerate() {
            modes = modes.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12. * s))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.mode = i;
                            cx.notify();
                        }),
                    )
                    .child(caption(
                        *name,
                        if i == self.mode { 30. * s } else { 22. * s },
                    ))
                    .child(caption(if i == self.mode { "◉" } else { "•" }, 17. * s)),
            );
        }
        root = root.child(modes);
        let selected = self.selected[self.mode];
        let elapsed = self.moved.elapsed().as_secs_f32() / 0.14;
        let shift = if elapsed < 1. {
            window.request_animation_frame();
            (1. - elapsed).powi(2) * 38. * self.direction
        } else {
            0.
        };
        let n = self.count();
        for offset in -2isize..=2 {
            if n == 0
                || (n < 5
                    && (selected as isize + offset < 0 || selected as isize + offset >= n as isize))
            {
                continue;
            }
            let i = (selected as isize + offset).rem_euclid(n as isize) as usize;
            let mut tile = panel(mid - 58. + offset as f32 * 124. + shift, 32., 116., 116., s)
                .border(px(4. * s))
                .border_color(if offset == 0 {
                    rgba(0xfffaf5ff)
                } else {
                    rgba(0)
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, _, _, cx| {
                        v.step(offset);
                        cx.notify();
                    }),
                );
            tile = if self.mode == 1 {
                tile.child(img(self.covers[i].clone()).size_full())
            } else {
                tile.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgba(0x201d27e8))
                        .child(caption(ICONS[i], 48. * s)),
                )
            };
            root = root.child(tile);
        }
        let name = match self.mode {
            0 => CONTROLS[selected],
            1 => NAMES[selected],
            _ => "本地点播",
        };
        let detail = if !self.message.is_empty() {
            self.message.as_str()
        } else if self.mode == 1 {
            "已关闭"
        } else if self.mode == 2 {
            "尚未添加曲目"
        } else {
            ""
        };
        root = root
            .child(panel(mid + 325., 72., 280., 45., s).child(caption("空格  打开", 23. * s)))
            .child(
                panel(mid - 135., 161., 270., 35., s)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(caption("‹", 24. * s))
                    .child(
                        div()
                            .relative()
                            .w(px(200. * s))
                            .h(px(5. * s))
                            .bg(rgba(0xffffff65))
                            .child(
                                div()
                                    .absolute()
                                    .left(px((selected as f32 / (n.max(2) - 1) as f32) * 180. * s))
                                    .w(px(20. * s))
                                    .h(px(5. * s))
                                    .bg(rgb(0xfafafa)),
                            ),
                    )
                    .child(caption("›", 24. * s)),
            )
            .child(
                panel(mid - 420., 202., 840., 145., s)
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(caption(name, 34. * s))
                    .child(caption(detail, 21. * s)),
            );
        root
    }
}

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        let opts = WindowOptions {
            titlebar: None,
            show: false,
            focus: false,
            is_movable: false,
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| Overlay::open(w, cx)))
            .expect("Could not open VI-Radio");
    });
}
