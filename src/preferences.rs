use crate::library::{self, Source};
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::{fs, io, path::Path};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Network {
    mode: usize,
    address: String,
    username: String,
    password: String,
}
impl Network {
    pub fn proxy(&self, destination: &str) -> io::Result<Option<String>> {
        let bad = || io::Error::other("无效的代理地址");
        if self.mode == 0 {
            return Ok(Some(String::new()));
        }
        if self.mode == 1 {
            for k in ["HTTPS_PROXY", "ALL_PROXY", "HTTP_PROXY"] {
                if let Ok(v) = std::env::var(k) {
                    if !v.is_empty() {
                        return Ok(Some(v));
                    }
                }
            }
            use windows::{
                Foundation::Uri, Networking::Connectivity::NetworkInformation, core::HSTRING,
            };
            let _apartment = crate::apartment::Apartment::enter()?;
            let uri = Uri::CreateUri(&HSTRING::from(destination))?;
            let config = NetworkInformation::GetProxyConfigurationAsync(&uri)?.get()?;
            let proxies = config.ProxyUris()?;
            let proxy = if proxies.Size()? > 0 {
                proxies.GetAt(0)?.AbsoluteUri()?.to_string()
            } else if config.CanConnectDirectly()? {
                String::new()
            } else {
                return Err(io::Error::other("系统未提供可用代理"));
            };
            return Ok(Some(proxy));
        }
        let mut u = url::Url::parse(&self.address).map_err(|_| bad())?;
        if !matches!(
            u.scheme(),
            "https" | "http" | "socks4" | "socks5" | "socks5h"
        ) || u.host().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return Err(bad());
        }
        if !self.username.is_empty() {
            u.set_username(&self.username).map_err(|_| bad())?;
            u.set_password(Some(&self.password)).map_err(|_| bad())?;
        }
        Ok(Some(u.to_string()))
    }
}
pub fn proxy_env(cmd: &mut Command, proxy: Option<&str>) {
    if let Some(value) = proxy {
        for key in ["http_proxy", "https_proxy", "HTTPS_PROXY", "ALL_PROXY"] {
            cmd.env(key, value);
        }
        cmd.env(
            "NO_PROXY",
            if value.is_empty() {
                "*"
            } else {
                "localhost,127.0.0.1"
            },
        );
    }
}

pub const KEYS: [&str; 11] = [
    "全局呼出",
    "上一分类",
    "下一分类",
    "上一项",
    "下一项",
    "确认／播放",
    "返回",
    "状态卡翻页",
    "恢复默认",
    "上一设置分组",
    "下一设置分组",
];
pub const FIELDS: [&str; 11] = [
    "电脑品牌",
    "用户名",
    "显示品牌标志",
    "电源状态",
    "CPU 占用",
    "内存占用",
    "磁盘读取",
    "网络接收",
    "网络发送",
    "GPU 占用",
    "显存占用",
];
pub const GROUPS: [&str; 6] = ["外观", "操作", "播放", "电脑状态", "网络", "更新"];

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Prefs {
    pub scale: u16,
    pub blur: u8,
    pub blur_mode: usize,
    pub keys: [String; 11],
    pub volume: u8,
    pub quality: usize,
    pub gugu: bool,
    pub source: Source,
    pub mix: bool,
    pub random: bool,
    pub last: String,
    pub status: bool,
    pub fields: [bool; 11],
    pub logo: String,
    pub mirror_on: bool,
    pub mirror: String,
    pub proxy_mode: usize,
    pub proxy: String,
    pub username: String,
    pub auto: [bool; 3],
    pub repository: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            scale: 100,
            blur: 16,
            blur_mode: 1,
            keys: [
                "alt-shift-r",
                "up",
                "down",
                "left",
                "right",
                "space",
                "escape",
                "tab",
                "delete",
                "pageup",
                "pagedown",
            ]
            .map(String::from),
            volume: 60,
            quality: 0,
            gugu: false,
            source: Source::YouTube,
            mix: false,
            random: false,
            last: "flash-fm".into(),
            status: true,
            fields: [true; 11],
            logo: String::new(),
            mirror_on: false,
            mirror: String::new(),
            proxy_mode: 1,
            proxy: String::new(),
            username: String::new(),
            auto: [false; 3],
            repository: option_env!("VI_RADIO_RELEASE_REPO")
                .unwrap_or("")
                .to_string(),
        }
    }
}

impl Prefs {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join("settings.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut p: Self = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        p.scale = p.scale.clamp(65, 140);
        p.blur = p.blur.min(48);
        p.volume = p.volume.min(100);
        p.quality = p.quality.min(2);
        p.blur_mode = p.blur_mode.min(2);
        p.proxy_mode = p.proxy_mode.min(2);
        if p.gugu {
            p.source = Source::Bilibili;
        }
        Ok(p)
    }
    pub fn save(&self) -> io::Result<()> {
        library::write_json(&library::home_dir().join("settings.json"), self)
    }
    pub fn network(&self) -> serde_json::Value {
        serde_json::json!({"mode":self.proxy_mode,"address":self.proxy,"username":self.username,"password":password().unwrap_or_default()})
    }
    pub fn rows(&self, group: usize) -> Vec<(&'static str, String)> {
        fn switch(b: bool) -> String {
            if b { "开启" } else { "关闭" }.into()
        }
        match group {
            0 => vec![
                ("界面大小", format!("{}%", self.scale)),
                ("背景模糊强度", self.blur.to_string()),
                (
                    "桌面背景",
                    ["实时模糊", "呼出时固定", "动画结束时固定"][self.blur_mode].into(),
                ),
            ],
            1 => KEYS
                .into_iter()
                .zip(self.keys.iter().map(|s| key_label(s)))
                .collect(),
            2 => vec![
                ("音量", format!("{}%", self.volume)),
                ("音质", ["最高", "标准", "省流"][self.quality].into()),
                (
                    "解析后端",
                    if self.gugu { "GuguPlayer" } else { "yt-dlp" }.into(),
                ),
                (
                    "电台来源",
                    if self.source == Source::YouTube {
                        "YouTube"
                    } else {
                        "bilibili"
                    }
                    .into(),
                ),
                (
                    "节目编排",
                    if self.mix {
                        "整轨＋时间戳"
                    } else {
                        "单曲列表"
                    }
                    .into(),
                ),
                (
                    "启动选台",
                    if self.random {
                        "随机电台"
                    } else {
                        "上次收听"
                    }
                    .into(),
                ),
                ("本地点播索引", "打开 radio-library.json".into()),
            ],
            3 => {
                let logo = if self.logo.is_empty() {
                    "自动".to_string()
                } else {
                    self.logo.clone()
                };
                let mut rows: Vec<(&'static str, String)> =
                    vec![("显示状态卡", switch(self.status))];
                for (i, label) in FIELDS.into_iter().enumerate() {
                    rows.push((label, switch(self.fields[i])));
                    if i == 2 {
                        rows.push(("品牌标志", logo.clone()));
                    }
                }
                rows
            }
            4 => vec![
                ("使用 GitHub 镜像", switch(self.mirror_on)),
                ("镜像前缀", self.mirror.clone()),
                (
                    "代理方式",
                    ["关闭", "跟随系统", "手动"][self.proxy_mode].into(),
                ),
                ("代理地址", self.proxy.clone()),
                ("代理用户名", self.username.clone()),
                (
                    "代理密码",
                    if password().is_some() {
                        "••••••"
                    } else {
                        "未设置"
                    }
                    .into(),
                ),
            ],
            _ => vec![
                ("软件自动更新", switch(self.auto[0])),
                ("yt-dlp 自动更新", switch(self.auto[1])),
                ("GuguPlayer 自动更新", switch(self.auto[2])),
                ("软件发布仓库", self.repository.clone()),
                ("检查软件更新", "立即检查".into()),
            ],
        }
    }
}

pub fn key_label(s: &str) -> String {
    match s {
        "space" => "空格".into(),
        "escape" => "Esc".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        _ => s.replace('-', " + ").to_ascii_uppercase(),
    }
}

fn cred_target() -> Vec<u16> {
    "VI-Radio/Proxy".encode_utf16().chain(Some(0)).collect()
}
use windows_sys::Win32::Security::Credentials::*;
pub fn password() -> Option<String> {
    unsafe {
        let mut cred = std::ptr::null_mut();
        if CredReadW(cred_target().as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 {
            return None;
        }
        let value = if (*cred).CredentialBlobSize == 0 {
            None
        } else {
            let data = std::slice::from_raw_parts(
                (*cred).CredentialBlob,
                (*cred).CredentialBlobSize as usize,
            );
            String::from_utf8(data.to_vec()).ok()
        };
        CredFree(cred.cast());
        value
    }
}
pub fn set_password(s: &str) -> io::Result<()> {
    let mut target = cred_target();
    if s.is_empty() {
        if password().is_none() {
            return Ok(());
        }
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
    } else {
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlobSize: s.len() as u32,
            CredentialBlob: s.as_ptr() as *mut u8,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        if unsafe { CredWriteW(&cred, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
