use crate::{
    Overlay, desktop, library, player,
    preferences::{self, GROUPS, Prefs, key_label},
};
use gpui_kit::{prelude::*, *};

#[derive(Default)]
pub struct Settings {
    pub group: usize,
    row: usize,
    detail: bool,
    edit: Option<String>,
}

pub fn binding(k: &Keystroke) -> String {
    let m = k.modifiers;
    let mut keys = Vec::new();
    for (on, key) in [
        (m.control, "ctrl"),
        (m.alt, "alt"),
        (m.shift, "shift"),
        (m.platform, "win"),
    ] {
        if on {
            keys.push(key);
        }
    }
    keys.push(&k.key);
    keys.join("-")
}

impl Overlay {
    pub fn save_prefs(&mut self) {
        if let Err(e) = self.prefs.save() {
            self.message = format!("保存失败：{e}");
        }
    }
    fn group(&mut self, i: usize, detail: bool) {
        self.settings = Some(Settings {
            group: i,
            row: 0,
            detail,
            edit: None,
        });
        self.message.clear();
    }
    fn open_menu_item(&mut self, i: usize, w: &Window, cx: &mut Context<Self>) {
        if i == GROUPS.len() {
            self.quit(w, cx);
        } else {
            self.group(i, true);
        }
    }
    pub fn settings_key(
        &mut self,
        e: &KeyDownEvent,
        action: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let st = self.settings.as_mut().unwrap();
        let (g, r) = (st.group, st.row);
        if let Some(buf) = &mut st.edit {
            if e.keystroke.key == "escape" {
                st.edit = None;
                return;
            }
            if g == 1 {
                let val = binding(&e.keystroke);
                if self.set_binding(r, &val, w) {
                    self.settings.as_mut().unwrap().edit = None;
                    self.save_prefs();
                }
            } else if e.keystroke.key == "enter" {
                self.save_edit();
            } else if e.keystroke.key == "backspace" {
                buf.pop();
            } else if e.keystroke.modifiers.control && e.keystroke.key == "v" {
                if let Some(v) = cx.read_from_clipboard().and_then(|s| s.text()) {
                    buf.push_str(&v);
                }
            } else if let Some(ch) = &e.keystroke.key_char {
                if !ch.chars().any(char::is_control) {
                    buf.push_str(ch);
                }
            }
            return;
        }
        if !st.detail {
            let count = GROUPS.len() + 1;
            match action {
                Some(1 | 3 | 9) => self.group((g + count - 1) % count, false),
                Some(2 | 4 | 10) => self.group((g + 1) % count, false),
                Some(5) if !e.is_held => self.open_menu_item(g, w, cx),
                Some(6) => self.settings = None,
                _ => {}
            }
            return;
        }
        let n = self.prefs.rows(g).len();
        // Only sliders and multi-option rows adjust with left/right. Switches,
        // text fields and one-shot actions page between groups instead.
        let adjustable = matches!(
            (g, r),
            (0, 0) | (0, 1) | (0, 2) | (2, 0..=5) | (3, 4) | (4, 2)
        );
        match action {
            Some(1) => st.row = (r + n - 1) % n,
            Some(2) => st.row = (r + 1) % n,
            Some(3) if adjustable => self.change(-1, false, w, cx),
            Some(4) if adjustable => self.change(1, false, w, cx),
            Some(3 | 9) => self.group((g + 5) % 6, true),
            Some(4 | 10) => self.group((g + 1) % 6, true),
            Some(6) => self.group(g, false),
            Some(5) if !e.is_held => self.change(1, false, w, cx),
            Some(8) if !e.is_held => self.change(1, true, w, cx),
            _ => {}
        }
    }
    fn set_binding(&mut self, row: usize, val: &str, w: &Window) -> bool {
        if val == self.prefs.keys[row] {
            return true;
        }
        if self.prefs.keys.iter().any(|s| s == val) || (row != 5 && val == "enter") {
            self.message = "快捷键已被其他操作使用".into();
            return false;
        }
        if row == 0 {
            if let Err(e) = desktop::rebind(desktop::hwnd(w), val, &self.prefs.keys[0]) {
                self.message = e.to_string();
                return false;
            }
        }
        self.prefs.keys[row] = val.into();
        self.message.clear();
        true
    }
    fn save_edit(&mut self) {
        let st = self.settings.as_ref().unwrap();
        if let Some(val) = &st.edit {
            if self.store_text(st.group, st.row, val.trim().to_string()) {
                self.settings.as_mut().unwrap().edit = None;
                self.save_prefs();
            }
        }
    }

    fn store_text(&mut self, g: usize, r: usize, val: String) -> bool {
        let valid = match (g, r) {
            (4, 1) => val.is_empty() || val.starts_with("https://"),
            (4, 3) => {
                val.is_empty()
                    || ([
                        "http://",
                        "https://",
                        "socks4://",
                        "socks5://",
                        "socks5h://",
                    ]
                    .iter()
                    .any(|s| val.starts_with(s))
                        && !val.contains('@'))
            }
            (5, 3) => {
                val.is_empty()
                    || (val.split('/').count() == 2
                        && val.split('/').all(|s| {
                            !s.is_empty()
                                && s != "."
                                && s != ".."
                                && s.bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                        }))
            }
            _ => true,
        };
        if !valid {
            self.message = "地址格式无效".into();
            return false;
        }
        match (g, r) {
            (4, 1) => self.prefs.mirror = val,
            (4, 3) => self.prefs.proxy = val,
            (4, 4) => self.prefs.username = val,
            (4, 5) => {
                if let Err(e) = preferences::set_password(&val) {
                    self.message = e.to_string();
                    return false;
                }
            }
            (5, 3) => self.prefs.repository = val,
            _ => {}
        }
        self.message.clear();
        true
    }
    fn change(&mut self, d: i32, reset: bool, w: &mut Window, cx: &mut Context<Self>) {
        let st = self.settings.as_ref().unwrap();
        let (g, r) = (st.group, st.row);
        let def = Prefs::default();
        self.message.clear();
        macro_rules! setting {
            ($field:ident,$value:expr) => {
                self.prefs.$field = if reset { def.$field } else { $value }
            };
        }
        match (g, r) {
            (0, 0) => setting!(
                scale,
                (self.prefs.scale as i32 + 5 * d).clamp(65, 140) as u16
            ),
            (0, 1) => setting!(blur, (self.prefs.blur as i32 + 2 * d).clamp(0, 48) as u8),
            (0, 2) => setting!(
                blur_mode,
                (self.prefs.blur_mode as i32 + d).rem_euclid(3) as usize
            ),
            (1, _) => {
                if reset {
                    self.set_binding(r, &def.keys[r], w);
                } else {
                    self.settings.as_mut().unwrap().edit = Some(String::new());
                    return;
                }
            }
            (2, 0) => {
                setting!(
                    volume,
                    (self.prefs.volume as i32 + 5 * d).clamp(0, 100) as u8
                );
                if let Some(p) = &mut self.player {
                    p.set_volume(self.prefs.volume);
                }
            }
            (2, 1) => {
                setting!(
                    quality,
                    (self.prefs.quality as i32 + d).rem_euclid(3) as usize
                );
                if self.active.is_some() {
                    self.stop_playback();
                }
            }
            (2, 2..=4) => {
                match r {
                    2 => {
                        setting!(gugu, !self.prefs.gugu);
                        if self.prefs.gugu {
                            self.prefs.source = library::Source::Bilibili;
                        }
                    }
                    3 => {
                        if self.prefs.gugu {
                            self.message = "GuguPlayer 支持 bilibili 来源".into();
                            return;
                        }
                        setting!(
                            source,
                            if self.prefs.source == library::Source::YouTube {
                                library::Source::Bilibili
                            } else {
                                library::Source::YouTube
                            }
                        );
                    }
                    _ => setting!(mix, !self.prefs.mix),
                }
                if self.active.is_some_and(|(m, _)| m == 1) {
                    self.stop_playback();
                }
                self.stations = self
                    .library
                    .stations
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.listed(self.prefs.source, self.prefs.mix))
                    .map(|(i, _)| i)
                    .collect();
                self.selected[1] = self
                    .stations
                    .iter()
                    .position(|&i| self.library.stations[i].id == self.prefs.last)
                    .unwrap_or(0);
            }
            (2, 5) => setting!(random, !self.prefs.random),
            (2, 6) if !reset => {
                let _ = player::hidden("notepad.exe")
                    .arg(library::home_dir().join(library::LIBRARY_FILE))
                    .spawn();
            }
            (3, 0) => {
                setting!(status, !self.prefs.status);
                if self.hardware.is_some() != self.prefs.status {
                    self.hardware = self.prefs.status.then(crate::hardware::Monitor::start);
                }
            }
            (3, 1..=3) => {
                self.prefs.fields[r - 1] = if reset {
                    true
                } else {
                    !self.prefs.fields[r - 1]
                };
            }
            (3, 4) => {
                let count = crate::BRANDS.len() + 1;
                let current = if self.prefs.logo.is_empty() {
                    0
                } else {
                    crate::BRANDS
                        .iter()
                        .position(|b| b.id == self.prefs.logo)
                        .map_or(0, |i| i + 1)
                };
                let next = if reset {
                    0
                } else {
                    (current as i32 + d).rem_euclid(count as i32) as usize
                };
                self.prefs.logo = if next == 0 {
                    String::new()
                } else {
                    crate::BRANDS[next - 1].id.to_string()
                };
                self.refresh_logo();
            }
            (3, 5..=12) => {
                self.prefs.fields[r - 2] = if reset {
                    true
                } else {
                    !self.prefs.fields[r - 2]
                };
            }
            (4, 0) => setting!(mirror_on, !self.prefs.mirror_on),
            (4, 2) => setting!(
                proxy_mode,
                (self.prefs.proxy_mode as i32 + d).rem_euclid(3) as usize
            ),
            (4, 1 | 3..=5) | (5, 3) => {
                if reset {
                    self.store_text(
                        g,
                        r,
                        if g == 5 {
                            def.repository
                        } else {
                            String::new()
                        },
                    );
                } else {
                    self.settings.as_mut().unwrap().edit = Some(if g == 4 && r == 5 {
                        String::new()
                    } else {
                        self.prefs.rows(g)[r].1.clone()
                    });
                    return;
                }
            }
            (5, 0..=2) => self.prefs.auto[r] = if reset { false } else { !self.prefs.auto[r] },
            (5, 4) if !reset => self.check_updates(true),
            _ => {}
        }
        if g == 0 && r > 0 {
            self.opened = std::time::Instant::now();
            self.live = desktop::exclude_capture(desktop::hwnd(w), true);
            if self.live && self.prefs.blur_mode == 1 {
                if let Some(next) = desktop::backdrop(self.area, self.prefs.blur as f32) {
                    if let Some(old) = self.background.replace(next) {
                        cx.drop_image(old, Some(w));
                    }
                }
                self.live = false;
                desktop::exclude_capture(desktop::hwnd(w), false);
            }
        }
        self.save_prefs();
    }

    pub fn settings_page(&self, s: f32, cx: &Context<Self>) -> Div {
        let st = self.settings.as_ref().unwrap();
        let (g, r) = (st.group, st.row);
        let mut page = div()
            .absolute()
            .size_full()
            .occlude()
            .text_size(px(25. * s));
        let mut actions = div()
            .absolute()
            .right(px(32. * s))
            .bottom(px(23. * s))
            .flex()
            .gap(px(20. * s))
            .text_size(px(20. * s));
        let editing = st.edit.is_some();
        for (action, label) in [
            (8, "还原此项"),
            (5, if editing { "保存" } else { "选择" }),
            (6, if editing { "取消" } else { "返回" }),
        ] {
            if (action == 8 && (!st.detail || editing))
                || (action == 5 && (!st.detail || editing && g == 1))
            {
                continue;
            }
            let key = if editing {
                if action == 5 {
                    "Enter".into()
                } else {
                    "Esc".into()
                }
            } else {
                key_label(&self.prefs.keys[action])
            };
            actions = actions.child(
                div()
                    .px(px(8. * s))
                    .cursor_pointer()
                    .child(format!("{key}  {label}"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, w, cx| {
                            match action {
                                5 if editing => v.save_edit(),
                                6 if editing => {
                                    v.settings.as_mut().unwrap().edit = None;
                                    v.message.clear();
                                }
                                6 if v.settings.as_ref().unwrap().detail => v.group(g, false),
                                6 => v.settings = None,
                                _ => v.change(1, action == 8, w, cx),
                            }
                            cx.notify();
                        }),
                    ),
            );
        }
        if !st.detail {
            let mut nav = div()
                .h_full()
                .w(px(540. * s))
                .bg(rgba(0x16151dec))
                .p(px(32. * s))
                .flex()
                .flex_col()
                .gap(px(10. * s))
                .child(
                    img(self.menu_mark.clone())
                        .w(px(134. * s))
                        .h(px(102. * s))
                        .mt(px(10. * s))
                        .mb(px(62. * s)),
                );
            for (i, label) in GROUPS.iter().copied().chain(["退出软件"]).enumerate() {
                nav = nav.child(
                    div()
                        .h(px(62. * s))
                        .px(px(18. * s))
                        .flex()
                        .items_center()
                        .gap(px(12. * s))
                        .cursor_pointer()
                        .when(i == g, |d| {
                            d.bg(linear_gradient(
                                90.,
                                linear_color_stop(rgb(0xfafafa), 0.),
                                linear_color_stop(rgb(0xabaaac), 1.),
                            ))
                            .text_color(rgb(0x201e23))
                        })
                        .child(div().font_family("Segoe Fluent Icons").child(
                            [
                                "\u{e790}", "\u{e765}", "\u{e8d6}", "\u{e7f4}", "\u{e774}",
                                "\u{e777}", "\u{e7e8}",
                            ][i],
                        ))
                        .child(label)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |v, _, w, cx| {
                                v.open_menu_item(i, w, cx);
                                cx.notify();
                            }),
                        ),
                );
            }
            return page.child(nav).child(actions);
        }
        page = page
            .bg(linear_gradient(
                32.,
                linear_color_stop(rgb(0x41294e), 0.),
                linear_color_stop(rgb(0x905387), 1.),
            ))
            .p(px(36. * s))
            .flex()
            .flex_col()
            .child(
                img(self.palms.clone())
                    .absolute()
                    .bottom(px(0.))
                    .right(px(0.))
                    .w(px(750. * s))
                    .h(px(542. * s))
                    .opacity(0.47),
            )
            .child(
                div()
                    .text_size(px(34. * s))
                    .font_weight(FontWeight::BOLD)
                    .child("设置"),
            );
        let mut tabs = div().flex().gap(px(3. * s)).mt(px(8. * s)).mb(px(50. * s));
        for (i, label) in GROUPS.iter().enumerate() {
            tabs = tabs.child(
                div()
                    .px(px(24. * s))
                    .py(px(4. * s))
                    .cursor_pointer()
                    .bg(rgba(0xe8dce337))
                    .when(i == g, |d| d.bg(rgb(0xfffaff)).text_color(rgb(0x201a22)))
                    .child(*label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.group(i, true);
                            cx.notify();
                        }),
                    ),
            );
        }
        let rows = self.prefs.rows(g);
        let mut list = div().flex().flex_col().w(relative(0.50)).child(
            div()
                .mb(px(14. * s))
                .text_size(px(30. * s))
                .child(GROUPS[g]),
        );
        for (i, (label, value)) in rows.iter().enumerate() {
            let displayed = if i == r {
                st.edit
                    .as_ref()
                    .map(|v| {
                        if g == 1 {
                            "按下新快捷键".into()
                        } else if g == 4 && r == 5 {
                            "•".repeat(v.chars().count()) + "│"
                        } else {
                            v.clone() + "│"
                        }
                    })
                    .unwrap_or_else(|| value.clone())
            } else {
                value.clone()
            };
            let level = match (g, i) {
                (0, 0) => Some((self.prefs.scale as f32 - 65.) / 75.),
                (0, 1) => Some(self.prefs.blur as f32 / 48.),
                (2, 0) => Some(self.prefs.volume as f32 / 100.),
                _ => None,
            };
            let adjust = |label, delta| {
                div().px(px(6. * s)).child(label).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, _, w, cx| {
                        cx.stop_propagation();
                        let st = v.settings.as_mut().unwrap();
                        st.row = i;
                        st.edit = None;
                        v.change(delta, false, w, cx);
                        cx.notify();
                    }),
                )
            };
            list = list.child(
                div()
                    .h(px(54. * s))
                    .px(px(15. * s))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgba(0xffffff27))
                    .cursor_pointer()
                    .when(i == r, |d| {
                        d.bg(linear_gradient(
                            90.,
                            linear_color_stop(rgb(0xfdf9fb), 0.),
                            linear_color_stop(rgb(0xcdb9c9), 1.),
                        ))
                        .text_color(rgb(0x211b23))
                    })
                    .child(*label)
                    .child(
                        div()
                            .w(px(360. * s))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(12. * s))
                            .when_some(level, |d, fraction| {
                                d.child(adjust("‹", -1))
                                    .child(
                                        div()
                                            .w(px(175. * s))
                                            .h(px(11. * s))
                                            .border_1()
                                            .border_color(rgb(0x392c3c))
                                            .bg(rgb(0x675469))
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(fraction))
                                                    .bg(rgb(0xec88aa)),
                                            ),
                                    )
                                    .child(
                                        div().w(px(86. * s)).flex().justify_end().child(
                                            div().truncate().child(displayed.clone()),
                                        ),
                                    )
                                    .child(adjust("›", 1))
                            })
                            .when(level.is_none(), |d| {
                                d.child(div().truncate().child(displayed.clone()))
                            }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, w, cx| {
                            let st = v.settings.as_mut().unwrap();
                            if st.row == i && st.edit.is_some() {
                                return;
                            }
                            st.row = i;
                            st.edit = None;
                            v.change(1, false, w, cx);
                            cx.notify();
                        }),
                    ),
            );
        }
        let help = if !self.message.is_empty() {
            self.message.clone()
        } else {
            match (g, r) {
                (0, 1) => "调整覆盖层下方桌面的模糊程度。",
                (0, 2) => "选择桌面画面更新的时机。",
                (1, _) => "选择后按下新的按键组合。",
                (2, 1) => "选择音源码率。GuguPlayer 固定取最佳音质。",
                (3, 4) => "选择状态卡显示的电脑品牌标志。",
                (2, 6) => "修改索引后重新启动电台。相对路径以配置目录为起点。",
                (4, 1) => "填写 HTTPS 镜像前缀。",
                (4, 3) => "支持 HTTP、HTTPS、SOCKS4 和 SOCKS5。",
                (5, 3) => "GitHub 仓库格式为 owner/repository。",
                _ => "",
            }
            .into()
        };
        page.child(tabs)
            .child(
                div().flex().gap(px(190. * s)).child(list).child(
                    div()
                        .w(relative(0.36))
                        .flex()
                        .flex_col()
                        .gap(px(15. * s))
                        .child(div().text_size(px(31. * s)).child(rows[r].0))
                        .child(help),
                ),
            )
            .child(actions)
    }
}
