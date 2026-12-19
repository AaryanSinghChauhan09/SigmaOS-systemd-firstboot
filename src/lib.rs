// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg_attr(not(test), forbid(unsafe_code))]
//! SigmaOS-systemd-firstboot: first-boot system identity setup.
//!
//! Like `systemd-firstboot(8)`: set hostname, locale and timezone
//! on a fresh system before first login. Writes the same files
//! the real tool touches:
//!
//! - `/etc/hostname` (single line, no newline per convention is OK —
//!   we write with trailing newline, systemd tolerates both)
//!   plus `hostnamectl set-hostname` when available.
//! - `/etc/locale.conf` — `LANG=`/`LANGUAGE=` keys, INI-ish
//!   `KEY=value`, comments `#`.
//! - `/etc/timezone` — single zone name; `timedatectl
//!   set-timezone` syncs the symlink + /etc/localtime.
//!
//! All writes are atomic (tmp+rename) with `.bak` backup.
//! `SIGMAOS_ETC_DIR` redirects all paths for testing.
//! `SIGMAOS_NO_SYSTEMCTL=1` skips hostnamectl/localectl/timedatectl.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Root for config files (default /etc).
fn etc_dir() -> PathBuf {
    std::env::var("SIGMAOS_ETC_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/etc"))
}

fn etc_path(name: &str) -> PathBuf {
    etc_dir().join(name)
}

/// Atomic write with .bak backup.
fn atomic_write(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if path.exists() {
        let bak = path.with_extension("bak");
        let _ = fs::copy(path, bak);
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)
}

// ================= hostname =================

/// Read /etc/hostname (trimmed; empty if missing).
pub fn hostname() -> io::Result<String> {
    let p = etc_path("hostname");
    if !p.exists() {
        return Ok(String::new());
    }
    Ok(fs::read_to_string(p)?.trim().to_string())
}

/// Validate a hostname per RFC 1123-ish rules systemd uses:
/// 1-63 chars per label implied (we check whole), letters/digits/
/// hyphens, no leading/trailing hyphen, total <= 253.
pub fn valid_hostname(h: &str) -> bool {
    if h.is_empty() || h.len() > 253 {
        return false;
    }
    h.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// Set hostname: write /etc/hostname + `hostnamectl set-hostname`.
pub fn set_hostname(h: &str) -> io::Result<()> {
    if !valid_hostname(h) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid hostname '{h}'"),
        ));
    }
    atomic_write(&etc_path("hostname"), &format!("{h}\n"))?;
    // keep the pretty /etc/machine-info in sync? systemd-firstboot
    // doesn't; hostnamectl does pretty hostname separately.
    if std::env::var("SIGMAOS_NO_SYSTEMCTL").is_err() {
        let _ = Command::new("hostnamectl")
            .args(["set-hostname", h])
            .status(); // best-effort (needs privileges)
    }
    Ok(())
}

// ================= locale =================

/// Parse /etc/locale.conf into key→value map.
/// Format: `KEY=value`, `#` comments, values may be quoted.
pub fn parse_locale_conf(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(eq) = line.find('=') else { continue };
        let k = line[..eq].trim().to_string();
        let mut v = line[eq + 1..].trim().to_string();
        // strip matching quotes
        if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
            v = v[1..v.len() - 1].to_string();
        }
        out.push((k, v));
    }
    out
}

/// Read locale.conf → map.
pub fn locale_conf() -> io::Result<Vec<(String, String)>> {
    let p = etc_path("locale.conf");
    if !p.exists() {
        return Ok(Vec::new());
    }
    Ok(parse_locale_conf(&fs::read_to_string(p)?))
}

/// Get one key from locale.conf.
pub fn locale_get(key: &str) -> io::Result<Option<String>> {
    Ok(locale_conf()?
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v))
}

/// Set a key in locale.conf, preserving other keys/comments order:
/// replace the line in place if the key exists, else append.
pub fn locale_set(key: &str, value: &str) -> io::Result<()> {
    let p = etc_path("locale.conf");
    let text = if p.exists() {
        fs::read_to_string(&p)?
    } else {
        String::new()
    };
    let mut out = String::new();
    let mut found = false;
    for raw in text.lines() {
        let line = raw.trim();
        let is_target = !line.starts_with('#')
            && line
                .find('=')
                .map(|eq| line[..eq].trim() == key)
                .unwrap_or(false);
        if is_target {
            out.push_str(&format!("{key}={value}\n"));
            found = true;
        } else {
            out.push_str(raw);
            out.push('\n');
        }
    }
    if !found {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("{key}={value}\n"));
    }
    atomic_write(&p, &out)?;
    if std::env::var("SIGMAOS_NO_SYSTEMCTL").is_err() && key == "LANG" {
        let _ = Command::new("localectl")
            .args(["set-locale", &format!("LANG={value}")])
            .status();
    }
    Ok(())
}

// ================= timezone =================

/// Read /etc/timezone (Debian-style) — zone name.
pub fn timezone() -> io::Result<String> {
    let p = etc_path("timezone");
    if !p.exists() {
        return Ok(String::new());
    }
    Ok(fs::read_to_string(p)?.trim().to_string())
}

/// Validate a tz name against zoneinfo dir if available.
pub fn valid_timezone(tz: &str) -> bool {
    if tz.is_empty() || tz.contains("..") || tz.starts_with('/') {
        return false;
    }
    let zoneinfo = PathBuf::from("/usr/share/zoneinfo");
    if zoneinfo.is_dir() {
        return zoneinfo.join(tz).exists();
    }
    // no zoneinfo — accept plausible names
    tz.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
}

/// Set timezone: /etc/timezone + `timedatectl set-timezone`.
pub fn set_timezone(tz: &str) -> io::Result<()> {
    if !valid_timezone(tz) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid timezone '{tz}'"),
        ));
    }
    atomic_write(&etc_path("timezone"), &format!("{tz}\n"))?;
    if std::env::var("SIGMAOS_NO_SYSTEMCTL").is_err() {
        let _ = Command::new("timedatectl")
            .args(["set-timezone", tz])
            .status();
    }
    Ok(())
}

/// List available timezones (zoneinfo scan, top-level regions).
pub fn list_timezones() -> Vec<String> {
    let mut out = Vec::new();
    let zi = PathBuf::from("/usr/share/zoneinfo");
    if let Ok(rd) = fs::read_dir(&zi) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with('.')
                || matches!(
                    name.as_str(),
                    "posix"
                        | "right"
                        | "localtime"
                        | "zone.tab"
                        | "zone1970.tab"
                        | "iso3166.tab"
                        | "leapseconds"
                        | "tzdata.zi"
                )
            {
                continue;
            }
            let p = ent.path();
            if p.is_dir() {
                if let Ok(sub) = fs::read_dir(&p) {
                    for s in sub.flatten() {
                        let sn = s.file_name().to_string_lossy().to_string();
                        if s.path().is_file() && !sn.starts_with('.') {
                            out.push(format!("{name}/{sn}"));
                        }
                    }
                }
            } else if p.is_file() {
                out.push(name);
            }
        }
    }
    out.sort();
    out
}

/// Current status of all firstboot targets.
pub fn status() -> io::Result<FirstbootStatus> {
    Ok(FirstbootStatus {
        hostname: hostname().unwrap_or_default(),
        lang: locale_get("LANG").ok().flatten().unwrap_or_default(),
        timezone: timezone().unwrap_or_default(),
    })
}

/// Status snapshot.
#[derive(Debug, Clone, Default)]
pub struct FirstbootStatus {
    /// Hostname.
    pub hostname: String,
    /// LANG.
    pub lang: String,
    /// Timezone.
    pub timezone: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());

    fn tmp_etc() -> PathBuf {
        let d = std::env::temp_dir().join(format!("firstboot-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn hostname_validation() {
        assert!(valid_hostname("sigmaos"));
        assert!(valid_hostname("host-01.example.com"));
        assert!(!valid_hostname(""));
        assert!(!valid_hostname("-bad"));
        assert!(!valid_hostname("bad-"));
        assert!(!valid_hostname("has space"));
        assert!(!valid_hostname("under_score"));
        assert!(!valid_hostname(&"a".repeat(254)));
    }

    #[test]
    fn hostname_roundtrip() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let etc = tmp_etc();
        unsafe {
            std::env::set_var("SIGMAOS_ETC_DIR", &etc);
            std::env::set_var("SIGMAOS_NO_SYSTEMCTL", "1");
        }
        set_hostname("testbox.sigmaos").unwrap();
        assert_eq!(hostname().unwrap(), "testbox.sigmaos");
        // .bak created on overwrite
        set_hostname("testbox2").unwrap();
        assert_eq!(hostname().unwrap(), "testbox2");
        assert!(etc.join("hostname.bak").exists());
        unsafe {
            std::env::remove_var("SIGMAOS_ETC_DIR");
            std::env::remove_var("SIGMAOS_NO_SYSTEMCTL");
        }
    }

    #[test]
    fn locale_parse_and_set() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let etc = tmp_etc();
        fs::write(
            etc.join("locale.conf"),
            "# comment\nLANG=en_US.UTF-8\nLC_TIME=\"C\"\n",
        )
        .unwrap();
        unsafe {
            std::env::set_var("SIGMAOS_ETC_DIR", &etc);
            std::env::set_var("SIGMAOS_NO_SYSTEMCTL", "1");
        }
        let kv = locale_conf().unwrap();
        assert_eq!(kv.len(), 2);
        assert_eq!(locale_get("LANG").unwrap().as_deref(), Some("en_US.UTF-8"));
        assert_eq!(locale_get("LC_TIME").unwrap().as_deref(), Some("C"));
        // set existing key preserves others + comments
        locale_set("LANG", "de_DE.UTF-8").unwrap();
        let text = fs::read_to_string(etc.join("locale.conf")).unwrap();
        assert!(text.contains("# comment"));
        assert!(text.contains("LC_TIME=\"C\""));
        assert!(text.contains("LANG=de_DE.UTF-8"));
        // set new key appends
        locale_set("LC_NUMERIC", "fr_FR.UTF-8").unwrap();
        assert_eq!(
            locale_get("LC_NUMERIC").unwrap().as_deref(),
            Some("fr_FR.UTF-8")
        );
        unsafe {
            std::env::remove_var("SIGMAOS_ETC_DIR");
            std::env::remove_var("SIGMAOS_NO_SYSTEMCTL");
        }
    }

    #[test]
    fn timezone_valid() {
        assert!(valid_timezone("UTC"));
        assert!(valid_timezone("Asia/Kolkata"));
        assert!(!valid_timezone(""));
        assert!(!valid_timezone("../etc"));
        assert!(!valid_timezone("/abs"));
        assert!(!valid_timezone("nonexistent/zone"));
    }

    #[test]
    fn timezone_roundtrip() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let etc = tmp_etc();
        unsafe {
            std::env::set_var("SIGMAOS_ETC_DIR", &etc);
            std::env::set_var("SIGMAOS_NO_SYSTEMCTL", "1");
        }
        set_timezone("Europe/Berlin").unwrap();
        assert_eq!(timezone().unwrap(), "Europe/Berlin");
        unsafe {
            std::env::remove_var("SIGMAOS_ETC_DIR");
            std::env::remove_var("SIGMAOS_NO_SYSTEMCTL");
        }
    }

    #[test]
    fn status_live() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            std::env::set_var("SIGMAOS_NO_SYSTEMCTL", "1");
        }
        let s = status().unwrap();
        eprintln!("host={} lang={} tz={}", s.hostname, s.lang, s.timezone);
        unsafe {
            std::env::remove_var("SIGMAOS_NO_SYSTEMCTL");
        }
    }
}
