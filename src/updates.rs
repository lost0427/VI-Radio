use crate::{
    library::home_dir,
    player::hidden,
    preferences::{Network, Prefs, proxy_env},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path, process::Stdio};

fn fail(msg: &str) -> io::Error {
    io::Error::other(msg)
}
fn fetch(url: &str, proxy: Option<&str>) -> io::Result<Vec<u8>> {
    let mut cmd = hidden("curl.exe");
    proxy_env(&mut cmd, proxy);
    let o = cmd
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "90",
            "--user-agent",
            "VI-Radio",
            "--",
            url,
        ])
        .stderr(Stdio::null())
        .output()?;
    if !o.status.success() {
        return Err(fail("无法下载更新，请检查仓库、网络和代理"));
    }
    Ok(o.stdout)
}
fn verified(path: &Path, data: &[u8], expected: &str) -> io::Result<()> {
    if expected.len() != 64
        || format!("{:x}", Sha256::digest(data)) != expected.to_ascii_lowercase()
    {
        return Err(fail("更新文件摘要不匹配"));
    }
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!("{}.part", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)
}
fn update(p: &Prefs, i: usize, manual: bool, proxy: Option<&str>) -> io::Result<String> {
    let tools = home_dir().join("tools");
    let mirror = |url: &str| {
        if p.mirror_on && !p.mirror.is_empty() {
            format!("{}/{}", p.mirror.trim_end_matches('/'), url)
        } else {
            url.into()
        }
    };
    if i == 2 {
        let url = "https://api.github.com/repos/Neboer/GuguPlayer/contents/BilibiliAPI.py";
        let file: Value = serde_json::from_slice(&fetch(url, proxy)?)?;
        let path = tools.join("gugu/BilibiliAPI.py");
        let commit = file["sha"]
            .as_str()
            .ok_or_else(|| fail("缺少 Git 对象摘要"))?;
        let asset = file["download_url"]
            .as_str()
            .ok_or_else(|| fail("缺少解析器地址"))?;
        let data = fetch(&mirror(asset), proxy)?;
        let mut child = hidden("git.exe")
            .args(["hash-object", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        use io::Write;
        child.stdin.take().unwrap().write_all(&data)?;
        let o = child.wait_with_output()?;
        if !o.status.success() || String::from_utf8_lossy(&o.stdout).trim() != commit {
            return Err(fail("GuguPlayer 源文件校验失败"));
        }
        if fs::read(&path).ok().as_deref() != Some(&data) {
            verified(&path, &data, &format!("{:x}", Sha256::digest(&data)))?;
        }
        return Ok("GuguPlayer 已是最新版本".into());
    }
    let (repo, name) = if i == 0 {
        (p.repository.as_str(), "vi-radio.exe")
    } else {
        ("yt-dlp/yt-dlp", "yt-dlp.exe")
    };
    if repo.is_empty() {
        return Err(fail("请先填写软件发布仓库"));
    }
    if repo.split('/').count() != 2
        || !repo.split('/').all(|s| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
    {
        return Err(fail("发布仓库格式无效"));
    }
    let release: Value = serde_json::from_slice(&fetch(
        &format!("https://api.github.com/repos/{repo}/releases/latest"),
        proxy,
    )?)?;
    let tag = release["tag_name"]
        .as_str()
        .ok_or_else(|| fail("仓库尚无发行版"))?;
    if i == 0 {
        let v = semver::Version::parse(tag.trim_start_matches('v'))
            .map_err(|_| fail("发行标签不是有效版本号"))?;
        if v <= semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap() {
            return Ok("软件已是最新版本".into());
        }
        if manual && !p.auto[0] {
            return Ok(format!("发现新版本 {tag}"));
        }
    }
    let asset = release["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|a| a["name"] == name))
        .ok_or_else(|| fail("发行版缺少 Windows 文件"))?;
    let hash = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .ok_or_else(|| fail("发行版缺少 SHA-256 摘要"))?;
    let path = if i == 0 {
        std::env::current_exe()?.with_extension("exe.next")
    } else {
        tools.join(name)
    };
    let ready = fs::read(&path).is_ok_and(|b| format!("{:x}", Sha256::digest(b)) == hash);
    if !ready {
        let url = asset["browser_download_url"]
            .as_str()
            .ok_or_else(|| fail("缺少下载地址"))?;
        verified(&path, &fetch(&mirror(url), proxy)?, hash)?;
    }
    if i == 0 {
        let exe = std::env::current_exe()?;
        hidden("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",
            "$ErrorActionPreference='Stop'; Wait-Process -Id ([int]$env:VI_UPDATE_PID) -ErrorAction SilentlyContinue; [IO.File]::Replace($env:VI_UPDATE_NEXT,$env:VI_UPDATE_TARGET,$null)"])
            .env("VI_UPDATE_PID",std::process::id().to_string()).env("VI_UPDATE_NEXT",path).env("VI_UPDATE_TARGET",exe)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    }
    Ok(format!("{name} {tag} 已下载"))
}

pub fn check(p: &Prefs, manual: bool) -> String {
    let network: Network = serde_json::from_value(p.network()).expect("network settings");
    let proxy = match network.proxy() {
        Ok(v) => v,
        Err(e) => return e.to_string(),
    };
    (0..3)
        .filter(|&i| if manual { i == 0 } else { p.auto[i] })
        .map(|i| update(p, i, manual, proxy.as_deref()).unwrap_or_else(|e| e.to_string()))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_bad_download_leaves_old_file() {
        let path = std::env::temp_dir().join(format!("vi-update-{}.test", std::process::id()));
        fs::write(&path, b"original").unwrap();
        assert!(verified(&path, b"new", "bad").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        fs::remove_file(path).unwrap();
    }
}
