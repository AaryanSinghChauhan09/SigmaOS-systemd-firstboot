//! SigmaOS-systemd-firstboot — first-boot identity CLI.
//!
//! Commands:
//!   status                    show hostname/LANG/timezone
//!   hostname [name]           get or set hostname
//!   locale [KEY [value]]      get locale.conf or set KEY=value
//!   timezone [zone]           get or set timezone
//!   timezones [filter]        list zoneinfo zones
//!   apply --hostname H --lang L --tz Z   set all at once
//!
//! Env: SIGMAOS_ETC_DIR, SIGMAOS_NO_SYSTEMCTL.

use std::process::ExitCode;

use systemd_firstboot::{
    list_timezones, locale_get, locale_set, set_hostname, set_timezone, status, timezone,
    valid_hostname, valid_timezone,
};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-firstboot: {msg}");
    ExitCode::from(1)
}

fn usage() -> ExitCode {
    eprintln!("usage: sigmaos-firstboot <status|hostname|locale|timezone|timezones|apply> ...");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        return usage();
    };
    match cmd.as_str() {
        "status" => match status() {
            Ok(s) => {
                println!(
                    "hostname: {}",
                    if s.hostname.is_empty() {
                        "(unset)"
                    } else {
                        &s.hostname
                    }
                );
                println!(
                    "LANG:     {}",
                    if s.lang.is_empty() {
                        "(unset)"
                    } else {
                        &s.lang
                    }
                );
                println!(
                    "timezone: {}",
                    if s.timezone.is_empty() {
                        "(unset)"
                    } else {
                        &s.timezone
                    }
                );
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        "hostname" => {
            if let Some(h) = args.get(1) {
                if !valid_hostname(h) {
                    return fail(format!("invalid hostname '{h}'"));
                }
                match set_hostname(h) {
                    Ok(()) => {
                        println!("hostname = {h}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                }
            } else {
                match systemd_firstboot::hostname() {
                    Ok(h) => {
                        println!("{h}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                }
            }
        }
        "locale" => match (args.get(1), args.get(2)) {
            (Some(key), Some(val)) => match locale_set(key, val) {
                Ok(()) => {
                    println!("{key}={val}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            },
            (Some(key), None) => match locale_get(key) {
                Ok(Some(v)) => {
                    println!("{v}");
                    ExitCode::SUCCESS
                }
                Ok(None) => fail(format!("{key}: unset")),
                Err(e) => fail(e),
            },
            _ => match systemd_firstboot::locale_conf() {
                Ok(kv) => {
                    for (k, v) in kv {
                        println!("{k}={v}");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            },
        },
        "timezone" => {
            if let Some(tz) = args.get(1) {
                if !valid_timezone(tz) {
                    return fail(format!("invalid timezone '{tz}'"));
                }
                match set_timezone(tz) {
                    Ok(()) => {
                        println!("timezone = {tz}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                }
            } else {
                match timezone() {
                    Ok(t) => {
                        println!("{t}");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e),
                }
            }
        }
        "timezones" => {
            let filter = args.get(1).map(String::as_str).unwrap_or("");
            let zones = list_timezones();
            let mut n = 0;
            for z in zones {
                if filter.is_empty() || z.contains(filter) {
                    println!("{z}");
                    n += 1;
                }
            }
            eprintln!("({n} zones)");
            ExitCode::SUCCESS
        }
        "apply" => {
            let mut h = None;
            let mut lang = None;
            let mut tz = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--hostname" => {
                        h = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--lang" => {
                        lang = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--tz" | "--timezone" => {
                        tz = args.get(i + 1).cloned();
                        i += 2;
                    }
                    _ => return usage(),
                }
            }
            if h.is_none() && lang.is_none() && tz.is_none() {
                return usage();
            }
            if let Some(h) = &h {
                if !valid_hostname(h) {
                    return fail(format!("invalid hostname '{h}'"));
                }
                if let Err(e) = set_hostname(h) {
                    return fail(e);
                }
            }
            if let Some(l) = &lang {
                if let Err(e) = locale_set("LANG", l) {
                    return fail(e);
                }
            }
            if let Some(t) = &tz {
                if !valid_timezone(t) {
                    return fail(format!("invalid timezone '{t}'"));
                }
                if let Err(e) = set_timezone(t) {
                    return fail(e);
                }
            }
            println!("applied");
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
