#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod desktop;
mod hardware;
use vi_radio::{COVERS, library, player, preferences};
mod settings_view;
mod system;
mod tray;

use gpui_kit::{prelude::*, *};
use library::Library;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::{HWND, RECT};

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
const ICONS: [&str; 8] = [
    "\u{e713}", "\u{e701}", "\u{e702}", "\u{e709}", "\u{e945}", "\u{e708}", "\u{e7ed}", "\u{e74f}",
];
const INFO: [&str; 11] = [
    "电脑品牌",
    "用户名",
    "品牌标志",
    "电源状态",
    "CPU 占用",
    "内存占用",
    "磁盘读取",
    "网络接收",
    "网络发送",
    "GPU 占用",
    "显存占用",
];

struct Overlay {
    focus: FocusHandle,
    visible: bool,
    previous: HWND,
    area: RECT,
    background: Option<Arc<RenderImage>>,
    covers: Vec<Arc<RenderImage>>,
    menu_mark: Arc<RenderImage>,
    palms: Arc<RenderImage>,
    mode: usize,
    selected: [usize; 3],
    status_page: usize,
    message: String,
    moved: Instant,
    direction: f32,
    library: Library,
    stations: Vec<usize>,
    prefs: preferences::Prefs,
    settings: Option<settings_view::Settings>,
    opened: Instant,
    live: bool,
    last_capture: Instant,
    player: Option<player::Player>,
    pending: Option<Pending>,
    active: Option<(usize, usize)>,
    retune_pending: bool,
    warm_pending: bool,
    warmed: HashSet<String>,
    neighbor_warmed: bool,
    song: String,
    monitor: Option<system::Monitor>,
    hardware: Option<hardware::Monitor>,
    metrics: serde_json::Value,
    switching: [bool; 8],
    requested: [Option<bool>; 8],
    logo: Option<Arc<RenderImage>>,
    update_rx: Option<std::sync::mpsc::Receiver<String>>,
}

// A station started while another one is still playing; it takes over on its
// first audio cue so the switch has no silence.
struct Pending {
    player: player::Player,
    mode: usize,
    index: usize,
}

fn artwork(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut im = image::load_from_memory(bytes).ok()?.into_rgba8();
    for pixel in im.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(im)])))
}

// Match the lowercase SystemManufacturer against each brand's aliases. When a
// logo is picked in settings, `Brand::id` is stored and selected directly.
pub(crate) struct Brand {
    pub(crate) id: &'static str,
    pub(crate) fits: &'static [&'static str],
    pub(crate) bytes: &'static [u8],
}

pub(crate) const BRANDS: &[Brand] = &[
    Brand {
        id: "asus",
        fits: &["asus"],
        bytes: include_bytes!("../assets/brands/asus.png"),
    },
    Brand {
        id: "acer",
        fits: &["acer"],
        bytes: include_bytes!("../assets/brands/acer.png"),
    },
    Brand {
        id: "lenovo",
        fits: &["lenovo"],
        bytes: include_bytes!("../assets/brands/lenovo.png"),
    },
    Brand {
        id: "alienware",
        fits: &["alienware"],
        bytes: include_bytes!("../assets/brands/alienware.png"),
    },
    Brand {
        id: "dell",
        fits: &["dell"],
        bytes: include_bytes!("../assets/brands/dell.png"),
    },
    Brand {
        id: "hp",
        fits: &["hp", "hewlett"],
        bytes: include_bytes!("../assets/brands/hp.png"),
    },
    Brand {
        id: "microsoft",
        fits: &["microsoft"],
        bytes: include_bytes!("../assets/brands/microsoft.png"),
    },
    Brand {
        id: "apple",
        fits: &["apple"],
        bytes: include_bytes!("../assets/brands/apple.png"),
    },
    Brand {
        id: "msi",
        fits: &["micro-star", "msi"],
        bytes: include_bytes!("../assets/brands/msi.png"),
    },
    Brand {
        id: "samsung",
        fits: &["samsung"],
        bytes: include_bytes!("../assets/brands/samsung.png"),
    },
    Brand {
        id: "lg",
        fits: &["lg electronics"],
        bytes: include_bytes!("../assets/brands/lg.png"),
    },
    Brand {
        id: "razer",
        fits: &["razer"],
        bytes: include_bytes!("../assets/brands/razer.png"),
    },
    Brand {
        id: "sony",
        fits: &["sony"],
        bytes: include_bytes!("../assets/brands/sony.png"),
    },
    Brand {
        id: "toshiba",
        fits: &["toshiba"],
        bytes: include_bytes!("../assets/brands/toshiba.png"),
    },
    Brand {
        id: "fujitsu",
        fits: &["fujitsu"],
        bytes: include_bytes!("../assets/brands/fujitsu.png"),
    },
    Brand {
        id: "panasonic",
        fits: &["panasonic"],
        bytes: include_bytes!("../assets/brands/panasonic.png"),
    },
    Brand {
        id: "google",
        fits: &["google"],
        bytes: include_bytes!("../assets/brands/google.png"),
    },
    Brand {
        id: "framework",
        fits: &["framework"],
        bytes: include_bytes!("../assets/brands/framework.png"),
    },
    Brand {
        id: "system76",
        fits: &["system76"],
        bytes: include_bytes!("../assets/brands/system76.png"),
    },
    Brand {
        id: "valve",
        fits: &["valve"],
        bytes: include_bytes!("../assets/brands/valve.png"),
    },
];

fn brand_logo(brand: &str) -> Option<Arc<RenderImage>> {
    BRANDS
        .iter()
        .find(|b| b.fits.iter().any(|name| brand.contains(name)))
        .and_then(|b| artwork(b.bytes))
}

fn logo_by_id(id: &str) -> Option<Arc<RenderImage>> {
    BRANDS
        .iter()
        .find(|b| b.id == id)
        .and_then(|b| artwork(b.bytes))
}

impl Overlay {
    fn check_updates(&mut self, manual: bool) {
        if self.update_rx.is_some() {
            return;
        }
        let prefs = self.prefs.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        self.message = "正在检查更新…".into();
        std::thread::spawn(move || {
            let _ = tx.send(vi_radio::updates::check(&prefs, manual));
        });
    }
    fn open(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let monitor = Some(system::Monitor::start());
        let focus = cx.focus_handle();
        let owner = desktop::foreground();
        let area = desktop::monitor(owner);
        let hwnd = desktop::hwnd(window);
        let mut message = String::new();
        let dir = library::home_dir();
        let prefs = preferences::Prefs::load(&dir).unwrap_or_else(|e| {
            message = format!("设置读取失败：{e}");
            preferences::Prefs::default()
        });
        let background = desktop::backdrop(area, prefs.blur as f32);
        let library = Library::load(&dir).unwrap_or_else(|e| {
            message = format!("节目表读取失败：{e}");
            Library::parse(include_str!("../assets/library.json"), &dir).expect("bundled library")
        });
        let covers = library
            .stations
            .iter()
            .map(|s| {
                std::fs::read(&s.cover)
                    .ok()
                    .and_then(|bytes| artwork(&bytes))
                    .unwrap_or_else(|| {
                        let bytes = COVERS.iter().find(|(id, _)| *id == s.id).map_or(
                            include_bytes!("../assets/vi-mark.png").as_slice(),
                            |(_, bytes)| *bytes,
                        );
                        artwork(bytes).unwrap()
                    })
            })
            .collect();
        let stations: Vec<_> = library
            .stations
            .iter()
            .enumerate()
            .filter(|(_, s)| s.listed(prefs.source, prefs.mix))
            .map(|(i, _)| i)
            .collect();
        let initial = if prefs.random && !stations.is_empty() {
            library::now_ms() as usize % stations.len()
        } else {
            stations
                .iter()
                .position(|&i| library.stations[i].id == prefs.last)
                .unwrap_or(0)
        };
        match desktop::install(hwnd) {
            Ok(rx) => cx
                .spawn_in(window, async move |view, cx| {
                    while let Ok(action) = rx.recv().await {
                        if view
                            .update_in(cx, |view, window, cx| {
                                view.desktop_action(action, window, cx)
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach(),
            Err(e) => message = format!("无法接收桌面操作：{e}"),
        }
        if let Err(e) = desktop::register(hwnd, &prefs.keys[0]) {
            message = format!("全局快捷键注册失败：{e}");
        }
        if let Err(e) = tray::add(hwnd) {
            message = e.to_string();
        }
        desktop::show(window, area, cx);
        window.set_window_title("VI-Radio");
        window.focus(&focus, cx);
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if view.update_in(cx, |view, w, cx| view.tick(w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut overlay = Self {
            focus,
            visible: true,
            previous: owner,
            area,
            background,
            covers,
            menu_mark: artwork(include_bytes!("../assets/vi-mark.png")).expect("menu mark"),
            palms: artwork(include_bytes!("../assets/palms.png")).expect("settings backdrop"),
            mode: 1,
            selected: [0, initial, 0],
            status_page: 0,
            message,
            moved: Instant::now(),
            direction: 0.,
            library,
            stations,
            live: prefs.blur_mode != 1 && desktop::exclude_capture(hwnd, true),
            hardware: prefs.status.then(hardware::Monitor::start),
            prefs,
            settings: None,
            opened: Instant::now(),
            last_capture: Instant::now(),
            player: None,
            pending: None,
            active: None,
            retune_pending: false,
            warm_pending: false,
            warmed: HashSet::new(),
            neighbor_warmed: false,
            song: String::new(),
            monitor,
            metrics: serde_json::Value::Null,
            switching: [false; 8],
            requested: [None; 8],
            logo: None,
            update_rx: None,
        };
        if overlay.prefs.auto.iter().any(|b| *b) {
            overlay.check_updates(false);
        }
        overlay.warm_selected();
        overlay.refresh_logo();
        overlay
    }

    fn desktop_action(
        &mut self,
        action: tray::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            tray::Action::Toggle => self.toggle(window, cx),
            tray::Action::Deactivated => {
                if self.visible && desktop::foreground() != desktop::hwnd(window) {
                    self.hide(window, None, cx);
                }
            }
            tray::Action::Show | tray::Action::Settings => {
                if !desktop::is_shown(desktop::hwnd(window)) {
                    self.toggle(window, cx);
                } else {
                    desktop::show(window, self.area, cx);
                    window.focus(&self.focus, cx);
                }
                if matches!(action, tray::Action::Settings) {
                    self.message.clear();
                    self.settings = Some(settings_view::Settings::default());
                }
            }
            tray::Action::Stop => {
                self.stop_playback();
                self.message.clear();
            }
            tray::Action::Quit => self.quit(window, cx),
        }
        cx.notify();
    }

    fn stop_playback(&mut self) {
        self.active = None;
        self.player = None;
        self.pending = None;
        self.song.clear();
        desktop::PLAYING.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    fn quit(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.stop_playback();
        self.monitor = None;
        self.hardware = None;
        tray::remove(desktop::hwnd(window));
        cx.quit();
    }

    fn hide(&mut self, window: &mut Window, restore_focus: Option<HWND>, cx: &mut Context<Self>) {
        let w = desktop::hwnd(window);
        self.visible = false;
        self.settings = None;
        if self.live {
            desktop::exclude_capture(w, false);
            self.live = false;
        }
        self.monitor = None;
        self.hardware = None;
        desktop::hide(w, restore_focus);
        if let Some(bg) = self.background.take() {
            cx.drop_image(bg, Some(window));
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let w = desktop::hwnd(window);
        if desktop::is_shown(w) {
            self.hide(window, Some(self.previous), cx);
        } else {
            self.monitor = Some(system::Monitor::start());
            self.hardware = self.prefs.status.then(hardware::Monitor::start);
            let foreground = desktop::foreground();
            if foreground != w && !foreground.is_null() {
                self.previous = foreground;
            }
            self.area = desktop::monitor(self.previous);
            self.background = desktop::backdrop(self.area, self.prefs.blur as f32);
            self.opened = Instant::now();
            self.live = self.prefs.blur_mode != 1 && desktop::exclude_capture(w, true);
            desktop::show(window, self.area, cx);
            window.focus(&self.focus, cx);
            self.visible = true;
        }
        cx.notify();
    }

    fn count(&self) -> usize {
        [
            CONTROLS.len(),
            self.stations.len(),
            self.library.local.len(),
        ][self.mode]
    }

    fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(result) = self.update_rx.as_ref().and_then(|r| r.try_recv().ok()) {
            self.message = result;
            self.update_rx = None;
            cx.notify();
        }
        // Swap to the pending station as soon as its first audio arrives.
        let mut pending_ready = None;
        let mut pending_fail = None;
        if let Some(pending) = &self.pending {
            loop {
                match pending.player.events.try_recv() {
                    Ok(e) => match e.event.as_str() {
                        "cue" => {
                            pending_ready = Some(e.text);
                            break;
                        }
                        "error" => {
                            pending_fail = Some(e.text);
                            break;
                        }
                        "ended" => {
                            pending_fail = Some("切换失败".into());
                            break;
                        }
                        _ => {}
                    },
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        pending_fail = Some("切换失败".into());
                        break;
                    }
                    Err(_) => break,
                }
            }
        }
        if let Some(song) = pending_ready {
            if let Some(pending) = self.pending.take() {
                self.player = Some(pending.player);
                self.active = Some((pending.mode, pending.index));
                self.song = song;
                self.message.clear();
                if let Some(p) = self.player.as_mut() {
                    p.set_volume(self.prefs.volume);
                }
                desktop::PLAYING.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            cx.notify();
        } else if let Some(text) = pending_fail {
            self.pending = None;
            self.message = format!("切换失败：{text}");
            cx.notify();
        }
        if (self.retune_pending || self.warm_pending)
            && self.moved.elapsed() >= Duration::from_millis(250)
        {
            let retune = self.retune_pending;
            self.retune_pending = false;
            self.warm_pending = false;
            if retune {
                if self.playing() {
                    self.start_selected();
                }
            } else {
                self.warm_selected();
            }
            cx.notify();
        }
        if !self.playing()
            && self.mode == 1
            && !self.neighbor_warmed
            && self.moved.elapsed() >= Duration::from_secs(1)
        {
            self.neighbor_warmed = true;
            self.warm_neighbors();
        }
        if self.visible && self.live && self.last_capture.elapsed() > Duration::from_millis(95) {
            if let Some(next) = desktop::backdrop(self.area, self.prefs.blur as f32) {
                if let Some(old) = self.background.replace(next) {
                    cx.drop_image(old, Some(w));
                }
                cx.notify();
            }
            self.last_capture = Instant::now();
            if self.prefs.blur_mode == 2 && self.opened.elapsed() > Duration::from_millis(260) {
                self.live = false;
                desktop::exclude_capture(desktop::hwnd(w), false);
            }
        }
        for data in self
            .hardware
            .iter()
            .flat_map(|m| m.events.try_iter())
            .chain(self.monitor.iter().flat_map(|m| m.events.try_iter()))
        {
            if data.get("brand").is_some() && self.metrics["brand"] != data["brand"] {
                let brand = data["brand"].as_str().unwrap_or("").to_lowercase();
                if self.prefs.logo.is_empty() {
                    self.logo = brand_logo(&brand);
                }
            }
            if let serde_json::Value::Object(fields) = data {
                for (key, value) in fields {
                    self.metrics[key] = value;
                }
            }
            cx.notify();
        }
        let mut finished = false;
        if let Some(p) = &self.player {
            loop {
                match p.events.try_recv() {
                    Ok(e) => {
                        match e.event.as_str() {
                            "cue" => self.song = e.text,
                            "ended" => finished = true,
                            "error" => {
                                self.message = e.text;
                                finished = true;
                            }
                            _ => {}
                        }
                        if self.visible {
                            cx.notify();
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        finished = true;
                        break;
                    }
                    Err(_) => break,
                }
            }
        }
        if finished {
            if self.pending.is_some() {
                // The old station stopped while the replacement is still
                // resolving; keep the pending one and stop reading the old.
                self.player = None;
                self.song.clear();
            } else {
                self.stop_playback();
            }
            cx.notify();
        }
    }

    fn control_state(&self, index: usize) -> Option<bool> {
        self.requested
            .get(index)
            .copied()
            .flatten()
            .or_else(|| system::state(&self.metrics, index))
    }

    fn apply_control(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Airplane mode changes the Wi-Fi and Bluetooth radios as one system operation.
        let group = if (1..=3).contains(&i) { 1 } else { i };
        if self.switching[group] {
            return;
        }
        let Some(target) = self.requested[i] else {
            return;
        };
        self.switching[group] = true;
        let job = cx
            .background_executor()
            .spawn(async move { system::run_worker(i, target) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update_in(cx, |v, w, cx| {
                v.switching[group] = false;
                let current =
                    v.visible && v.mode == 0 && v.selected[0] == i && v.settings.is_none();
                if v.requested[i] == Some(target) {
                    v.requested[i] = None;
                }
                match result {
                    Ok(on) => system::set_state(&mut v.metrics, i, on),
                    Err(e) if current && v.requested[i].is_none() => v.message = e,
                    Err(_) => {}
                }
                if v.visible {
                    v.monitor = Some(system::Monitor::start());
                }
                cx.notify();
                if group == 1 {
                    if let Some(next) = (1..=3).find(|&j| v.requested[j].is_some()) {
                        v.apply_control(next, w, cx);
                    }
                } else {
                    v.apply_control(i, w, cx);
                }
            });
        })
        .detach();
    }

    fn playing(&self) -> bool {
        self.active.is_some() || self.pending.is_some()
    }

    // Rebuild the status-card logo from the manual choice or the detected brand.
    pub(crate) fn refresh_logo(&mut self) {
        self.logo = if self.prefs.logo.is_empty() {
            let brand = self.metrics["brand"].as_str().unwrap_or("").to_lowercase();
            if brand.is_empty() {
                None
            } else {
                brand_logo(&brand)
            }
        } else {
            logo_by_id(&self.prefs.logo)
        };
    }

    fn start_selected(&mut self) {
        if self.mode == 0 || self.count() == 0 {
            return;
        }
        let i = self.selected[self.mode];
        if self.mode == 1 && self.library.stations[self.stations[i]].programs.is_empty() {
            return;
        }
        let switching = self.playing();
        let volume = if switching { 0 } else { self.prefs.volume };
        let request = if self.mode == 1 {
            let s = &self.library.stations[self.stations[i]];
            player::request(
                s.tracks(self.prefs.source, self.prefs.mix).unwrap(),
                self.library.epoch_ms,
                self.prefs.gugu,
                self.prefs.network(),
                volume,
                self.prefs.quality,
            )
        } else {
            let t = &self.library.local[i];
            if !t.path.is_file() {
                self.message = format!("找不到文件：{}", t.path.display());
                return;
            }
            player::local_request(t, volume)
        };
        match player::Player::start(&library::home_dir(), request) {
            Ok(p) => {
                if self.mode == 1 {
                    self.prefs.last = self.library.stations[self.stations[i]].id.clone();
                    self.save_prefs();
                }
                desktop::PLAYING.store(true, std::sync::atomic::Ordering::Relaxed);
                if switching {
                    self.pending = Some(Pending {
                        player: p,
                        mode: self.mode,
                        index: i,
                    });
                    self.message = "正在切换…".into();
                } else {
                    self.player = Some(p);
                    self.active = Some((self.mode, i));
                    self.song = "正在连接…".into();
                }
            }
            Err(e) => self.message = format!("无法启动音频：{e}"),
        }
    }

    // Resolve a station's current track in the background so the next play
    // starts from the cache.
    fn warm_station_index(&mut self, index: usize) {
        let Some(&station_index) = self.stations.get(index) else {
            return;
        };
        let (key, request) = {
            let station = &self.library.stations[station_index];
            let Some(tracks) = station.tracks(self.prefs.source, self.prefs.mix) else {
                return;
            };
            if tracks.is_empty() {
                return;
            }
            let (i, _) = library::locate(tracks, self.library.epoch_ms, library::now_ms());
            let key = format!("{}:{}:{}", station.id, tracks[i].id, self.prefs.quality);
            let request = player::warm(
                tracks,
                self.library.epoch_ms,
                self.prefs.gugu,
                self.prefs.network(),
                self.prefs.quality,
            );
            (key, request)
        };
        if self.warmed.contains(key.as_str()) {
            return;
        }
        if self.warmed.len() > 128 {
            self.warmed.clear();
        }
        self.warmed.insert(key);
        player::spawn_warm(&library::home_dir(), request);
    }

    fn warm_selected(&mut self) {
        if self.mode != 1 {
            return;
        }
        self.warm_station_index(self.selected[1]);
    }

    fn warm_neighbors(&mut self) {
        if self.mode != 1 {
            return;
        }
        let n = self.stations.len();
        if n < 2 {
            return;
        }
        let i = self.selected[1];
        for delta in [-1isize, 1] {
            let index = (i as isize + delta).rem_euclid(n as isize) as usize;
            if index != i {
                self.warm_station_index(index);
            }
        }
    }

    fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let i = self.selected[self.mode];
        self.message.clear();
        if self.mode == 0 {
            if i == 0 {
                self.settings = Some(settings_view::Settings::default());
            } else if let Some(on) = self.control_state(i) {
                self.requested[i] = Some(!on);
                cx.notify();
                self.apply_control(i, window, cx);
            }
            return;
        }
        if self.count() == 0 {
            return;
        }
        if self.playing() {
            self.stop_playback();
            return;
        }
        if self.mode == 1 && self.library.stations[self.stations[i]].programs.is_empty() {
            self.message = "暂无录音".into();
            return;
        }
        self.start_selected();
    }

    fn step(&mut self, delta: isize) {
        let n = self.count();
        if n > 0 {
            self.message.clear();
            let before = self.selected[self.mode];
            self.selected[self.mode] =
                (self.selected[self.mode] as isize + delta).rem_euclid(n as isize) as usize;
            self.direction = delta.signum() as f32;
            if delta != 0 {
                desktop::click_sound();
            }
            self.moved = Instant::now();
            if self.mode != 0 && self.selected[self.mode] != before {
                self.neighbor_warmed = false;
                if self.playing() {
                    self.warm_pending = false;
                    self.retune_pending = true;
                } else {
                    self.retune_pending = false;
                    self.warm_pending = true;
                }
            }
        }
    }

    fn select_mode(&mut self, mode: usize) {
        self.mode = mode;
        self.message.clear();
        self.pending = None;
        self.retune_pending = false;
        self.warm_pending = false;
        self.neighbor_warmed = false;
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let binding = settings_view::binding(&event.keystroke);
        let action = self
            .prefs
            .keys
            .iter()
            .position(|k| k == &binding)
            .or_else(|| (binding == "enter").then_some(5));
        if self.settings.is_some() {
            self.settings_key(event, action, window, cx);
            cx.notify();
            return;
        }
        match action {
            Some(6) => self.toggle(window, cx),
            Some(1) => self.select_mode((self.mode + 2) % 3),
            Some(2) => self.select_mode((self.mode + 1) % 3),
            Some(3) => self.step(-1),
            Some(4) => self.step(1),
            Some(7) if !event.is_held => self.next_status_page(),
            Some(5) if !event.is_held => self.activate(window, cx),
            _ => return,
        }
        cx.notify();
    }

    fn next_status_page(&mut self) {
        self.status_page = (self.status_page + 1) % 3;
    }

    fn status_card(&self, s: f32, cx: &Context<Self>) -> Div {
        let rows: &[usize] = match self.status_page {
            0 => &[3, 4, 5],
            1 => &[6, 7, 8],
            _ => &[9, 10],
        };
        let mut card = div()
            .absolute()
            .occlude()
            .right(px(32. * s))
            .bottom(px(28. * s))
            .w(px(432. * s))
            .flex()
            .flex_col();
        let mut dots = div()
            .flex()
            .justify_end()
            .items_center()
            .gap(px(9. * s))
            .mb(px(8. * s));
        for i in 0..3 {
            dots = dots.child(
                div()
                    .size(px(if i == self.status_page {
                        15. * s
                    } else {
                        11. * s
                    }))
                    .rounded_full()
                    .border(px(s))
                    .border_color(rgb(0x3a363c))
                    .bg(if i == self.status_page {
                        rgb(0xfaf8fa)
                    } else {
                        rgb(0x9a959e)
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.status_page = i;
                            cx.notify();
                        }),
                    ),
            );
        }
        dots = dots.child(
            div()
                .relative()
                .ml(px(7. * s))
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .absolute()
                        .bottom(relative(1.))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(hud_symbol(DOWN_MARK, 8., 5., s, 0xf2efeb)),
                )
                .child(keycap(&self.prefs.keys[7], false, s))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|v, _, _, cx| {
                        v.next_status_page();
                        cx.notify();
                    }),
                ),
        );
        let mut head = div()
            .h(px(72. * s))
            .px(px(13. * s))
            .flex()
            .items_center()
            .justify_between()
            .bg(rgba(0x282334db))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .when(self.prefs.fields[0], |d| {
                        d.child(caption(system::metric(&self.metrics, 0), 21. * s))
                    })
                    .when(self.prefs.fields[1], |d| {
                        d.child(caption(system::metric(&self.metrics, 1), 23. * s))
                    }),
            );
        head = if !self.prefs.fields[2] {
            head
        } else if let Some(logo) = &self.logo {
            head.child(
                img(logo.clone())
                    .w(px(126. * s))
                    .h(px(56. * s))
                    .object_fit(ObjectFit::Contain)
                    .opacity(0.5),
            )
        } else {
            head.child(
                div()
                    .font_family("Segoe Fluent Icons")
                    .text_size(px(42. * s))
                    .opacity(0.5)
                    .child("\u{e7f4}"),
            )
        };
        card = card.child(dots).child(head);
        for &i in rows {
            if !self.prefs.fields[i] {
                continue;
            }
            card = card.child(
                div()
                    .h(px(37. * s))
                    .px(px(13. * s))
                    .flex()
                    .justify_between()
                    .items_center()
                    .bg(rgba(0xaba5a785))
                    .border_b_1()
                    .border_color(rgba(0xffffff26))
                    .child(caption(INFO[i], 20. * s))
                    .child(caption(system::metric(&self.metrics, i), 20. * s)),
            );
        }
        card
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

// Coordinates are relative to the symbol's center, independent of the surrounding font.
const UP_DOWN: &[(f32, f32)] = &[
    (0., -8.),
    (4., -4.),
    (1., -4.),
    (1., 4.),
    (4., 4.),
    (0., 8.),
    (-4., 4.),
    (-1., 4.),
    (-1., -4.),
    (-4., -4.),
];
const KEY_ARROW: &[(f32, f32)] = &[
    (7., 0.),
    (2., -4.),
    (2., -1.),
    (-7., -1.),
    (-7., 1.),
    (2., 1.),
    (2., 4.),
];
const CHEVRON: &[(f32, f32)] = &[
    (-3.5, -7.),
    (3.5, 0.),
    (-3.5, 7.),
    (-5., 5.),
    (0., 0.),
    (-5., -5.),
];
const DOWN_MARK: &[(f32, f32)] = &[(-4., -2.5), (4., -2.5), (0., 2.5)];

fn hud_symbol(
    points: &'static [(f32, f32)],
    width: f32,
    height: f32,
    scale: f32,
    color: u32,
) -> impl IntoElement {
    let s = scale.abs();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut shape = PathBuilder::fill();
            for (i, &(x, y)) in points.iter().enumerate() {
                let p = bounds.center() + point(px(x * scale), px(y * s));
                if i == 0 {
                    shape.move_to(p);
                } else {
                    shape.line_to(p);
                }
            }
            shape.close();
            if let Ok(path) = shape.build() {
                window.paint_path(path, rgb(color));
            }
        },
    )
    .w(px(width * s))
    .h(px(height * s))
    .flex_none()
}

fn keycap(binding: &str, round: bool, s: f32) -> Div {
    let height = if round { 31. } else { 21. };
    let cap = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(height * s))
        .min_w(px(31. * s))
        .px(px(5. * s))
        .rounded(px(if round { height * s / 2. } else { 4. * s }))
        .bg(rgb(0xf2efeb))
        .border(px(1.5 * s))
        .border_color(rgb(0x302e32))
        .font_family("Segoe UI")
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(0x242125))
        .text_size(px(15. * s))
        .line_height(px(17. * s))
        .whitespace_nowrap();
    if matches!(binding, "left" | "right") {
        return cap.child(hud_symbol(
            KEY_ARROW,
            14.,
            8.,
            if binding == "left" { -s } else { s },
            0x242125,
        ));
    }
    if binding == "space" {
        return cap.child(
            div()
                .w(px(14. * s))
                .h(px(5. * s))
                .border_l(px(2. * s))
                .border_b(px(2. * s))
                .border_r(px(2. * s))
                .border_color(rgb(0x242125)),
        );
    }
    let label = binding
        .split('-')
        .map(|key| match key {
            "ctrl" => "Ctrl".into(),
            "shift" => "Shift".into(),
            "alt" => "Alt".into(),
            "win" => "Win".into(),
            "tab" => "Tab".into(),
            "enter" => "↵".into(),
            "space" => "␣".into(),
            other => preferences::key_label(other),
        })
        .collect::<Vec<_>>()
        .join("+");
    cap.child(label)
}

fn browse_button(button: Div, delta: isize, cx: &Context<Overlay>) -> Div {
    button.occlude().cursor_pointer().on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, _, _, cx| {
            v.step(delta);
            cx.notify();
        }),
    )
}

fn panel(x: f32, y: f32, w: f32, h: f32, s: f32) -> Div {
    div()
        .absolute()
        .occlude()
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
            .max(0.1)
            * self.prefs.scale as f32
            / 100.;
        let width = f32::from(view.width) / s;
        let mid = width / 2.;
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .key_context("RadioOverlay")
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
        if self.settings.is_some() {
            return root.child(self.settings_page(s, cx));
        }
        let mut modes = panel(mid - 480., 27., 138., 126., s)
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .child(
                div()
                    .absolute()
                    .right(px(15. * s))
                    .top(px(21. * s))
                    .w(px(2. * s))
                    .h(px(84. * s))
                    .bg(rgb(0xb5b2b5)),
            );
        for (i, name) in MODES.iter().enumerate() {
            modes = modes.child(
                div()
                    .flex()
                    .h(px(42. * s))
                    .items_center()
                    .gap(px(16. * s))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.select_mode(i);
                            cx.notify();
                        }),
                    )
                    .child(caption(
                        *name,
                        if i == self.mode { 30. * s } else { 22. * s },
                    ))
                    .child(
                        div()
                            .size(px(32. * s))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .size(px(if i == self.mode { 30. * s } else { 16. * s }))
                                    .rounded_full()
                                    .bg(rgb(0xf2f0f2))
                                    .border(px(1.5 * s))
                                    .border_color(rgb(0x3a363c))
                                    .when(i == self.mode, |d| {
                                        d.flex()
                                            .justify_center()
                                            .items_center()
                                            .child(hud_symbol(UP_DOWN, 8., 16., s, 0x343136))
                                    }),
                            ),
                    ),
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
        if n > 1 {
            for delta in [-1, 1] {
                let button = panel(mid + delta as f32 * 318. - 12., 69., 24., 42., s)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hud_symbol(CHEVRON, 12., 18., delta as f32 * s, 0xf7f5f3));
                root = root.child(browse_button(button, delta, cx));
            }
        }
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
                    cx.listener(move |v, _, w, cx| {
                        if offset != 0 {
                            v.step(offset);
                        } else {
                            v.activate(w, cx);
                        }
                        cx.notify();
                    }),
                );
            tile = if self.mode == 1 {
                tile.child(img(self.covers[self.stations[i]].clone()).size_full())
            } else {
                tile.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgba(0x201d27e8))
                        .font_family("Segoe Fluent Icons")
                        .text_size(px(48. * s))
                        .text_color(match self.control_state(i) {
                            Some(true) => rgb(0xa4df81),
                            Some(false) => rgb(0x95909b),
                            None if self.mode == 0 && i > 0 => rgb(0x67636c),
                            None => rgb(0xe2dee4),
                        })
                        .child(if self.mode == 0 { ICONS[i] } else { "\u{e8d6}" }),
                )
            };
            root = root.child(tile);
        }
        let station = self
            .stations
            .get(selected)
            .map(|&i| &self.library.stations[i]);
        let name = match self.mode {
            0 => CONTROLS[selected],
            1 => station.map(|s| s.name.as_str()).unwrap_or("没有可用电台"),
            _ => self
                .library
                .local
                .get(selected)
                .map(|t| t.title.as_str())
                .unwrap_or("本地点播"),
        };
        let detail: String = if !self.message.is_empty() {
            self.message.clone()
        } else if self.active == Some((self.mode, selected)) {
            self.song.clone()
        } else if let Some((playing_mode, playing_index)) = self.active {
            let playing = match playing_mode {
                1 => self
                    .stations
                    .get(playing_index)
                    .map(|&i| self.library.stations[i].name.as_str())
                    .unwrap_or(""),
                2 => self
                    .library
                    .local
                    .get(playing_index)
                    .map(|t| t.title.as_str())
                    .unwrap_or(""),
                _ => "",
            };
            format!("当前播放：{playing}")
        } else if self.mode == 1 {
            match station {
                Some(s) if s.programs.is_empty() => "暂无录音".into(),
                Some(_) => "已关闭".into(),
                None if self.prefs.mix => "暂无整轨节目".into(),
                None => "此来源暂无节目".into(),
            }
        } else if self.mode == 2 {
            self.library
                .local
                .get(selected)
                .map(|t| t.artist.clone())
                .unwrap_or_else(|| "请在 radio-library.json 的 local 中添加曲目".into())
        } else {
            match self.control_state(selected) {
                Some(true) => "已开启".into(),
                Some(false) => "已关闭".into(),
                None if selected > 0 && self.metrics.get("wifi").is_some() => "不可用".into(),
                None => String::new(),
            }
        };
        let can_activate = n > 0
            && (self.mode != 0 || selected == 0 || self.control_state(selected).is_some())
            && (self.mode != 1 || station.is_some_and(|s| !s.programs.is_empty()));
        root = root
            .when(can_activate, |d| {
                d.child(
                    div()
                        .absolute()
                        .occlude()
                        .left(px((mid + 336.) * s))
                        .top(px(69. * s))
                        .h(px(42. * s))
                        .flex()
                        .items_center()
                        .gap(px(8. * s))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|v, _, w, cx| {
                                v.activate(w, cx);
                                cx.notify();
                            }),
                        )
                        .child(keycap(&self.prefs.keys[5], true, s))
                        .child(caption(
                            if self.mode == 0 {
                                if self.control_state(selected) == Some(true) {
                                    "关闭"
                                } else {
                                    "打开"
                                }
                            } else if self.playing() {
                                "关闭"
                            } else {
                                "打开"
                            },
                            23. * s,
                        )),
                )
            })
            .child(
                panel(mid - 100., 163., 200., 34., s)
                    .flex()
                    .items_center()
                    .when(n > 1, |d| {
                        let mut bar = d;
                        for (delta, index) in [(-1, 3), (1, 4)] {
                            let button = div()
                                .absolute()
                                .top(px(0.))
                                .h_full()
                                .flex()
                                .items_center()
                                .when(delta < 0, |d| d.right(px(216. * s)))
                                .when(delta > 0, |d| d.left(px(216. * s)))
                                .child(keycap(&self.prefs.keys[index], false, s));
                            bar = bar.child(browse_button(button, delta, cx));
                        }
                        bar
                    })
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
                    ),
            )
            .child(
                panel(mid - 420., 202., 840., 145., s)
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(caption(name, 34. * s))
                    .children(detail.lines().map(|line| caption(line, 21. * s))),
            );
        root.when(self.prefs.status, |r| r.child(self.status_card(s, cx)))
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--set-control") {
        let args: Vec<_> = std::env::args().skip(2).collect();
        let result = match args.as_slice() {
            [index, target] => index
                .parse()
                .ok()
                .zip(target.parse().ok())
                .ok_or_else(|| "无效的开关参数".to_string())
                .and_then(|(i, on)| system::control(i, on)),
            _ => Err("无效的开关参数".to_string()),
        };
        println!("{}", serde_json::to_string(&result).unwrap());
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--audio-worker") {
        std::process::exit(vi_radio::audio::worker());
    }
    if std::env::args().nth(1).as_deref() == Some("--apply-update") {
        let mut args = std::env::args().skip(2);
        let pid = args.next().and_then(|s| s.parse::<u32>().ok());
        let digest = args.next();
        let helper = args.next();
        let success = match (pid, digest) {
            (Some(pid), Some(digest)) => {
                vi_radio::updates::apply_update(pid, &digest, helper.as_deref()).is_ok()
            }
            _ => false,
        };
        std::process::exit(if success { 0 } else { 1 });
    }
    let _instance = match tray::acquire_instance() {
        Ok(Some(lock)) => lock,
        Ok(None) => return,
        Err(error) => {
            let text: Vec<_> = format!("无法检查运行状态：{error}")
                .encode_utf16()
                .chain(Some(0))
                .collect();
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    windows_sys::w!("VI-Radio"),
                    0x10,
                );
            }
            return;
        }
    };
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("updater.exe"));
    }
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        // The overlay dispatches configurable keys itself. Keep Root's focus traversal out of its path.
        cx.bind_keys(
            ["tab", "shift-tab"].map(|key| KeyBinding::new(key, NoAction {}, Some("RadioOverlay"))),
        );
        let monitor = unsafe {
            use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
            MonitorFromWindow(desktop::foreground(), MONITOR_DEFAULTTONEAREST)
        };
        let opts = WindowOptions {
            display_id: Some(DisplayId::new(monitor as u64)),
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
