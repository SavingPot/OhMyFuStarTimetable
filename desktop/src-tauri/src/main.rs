use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use chrono::{Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WebviewUrl, WindowEvent};
use tauri_plugin_notification::NotificationExt;

const ENDPOINT: &str = "https://jwglxt.fjnu.edu.cn/jwglxt/kbcx/xskbcxMobile_cxXsgrkb.html";
const PAGE_URL: &str =
    "https://jwglxt.fjnu.edu.cn/jwglxt/kbcx/xskbcxMobile_cxTimeTableIndex.html";
const UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/120 Safari/537.36";
const WORKBENCH_BASE: &str =
    "https://org.app.fjnu.edu.cn/workbench/member/app/getOauthCodeNew";
const SSO_CAPTURE_HOST: &str = "omf-sso.invalid";
const SSO_CAPTURE_SCRIPT: &str = r#"
(function () {
  if (window.__omfSsoHooked) return;
  window.__omfSsoHooked = true;
  var token = '';
  var sno = '';
  var sent = false;
  function emit() {
    if (!token || !sno || sent) return;
    sent = true;
    try {
      window.location.href = 'https://omf-sso.invalid/capture?token=' +
        encodeURIComponent(token) + '&sno=' + encodeURIComponent(sno);
    } catch (e) {}
  }
  function captureSno(url) {
    var m = String(url || '').match(/[?&]sno=([^&]+)/);
    if (m) { sno = decodeURIComponent(m[1]); emit(); }
  }
  var open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url) {
    try { this.__omfUrl = String(url); captureSno(this.__omfUrl); } catch (e) {}
    return open.apply(this, arguments);
  };
  var send = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.send = function () {
    try {
      if (this.__omfUrl && this.__omfUrl.indexOf('/g/admin/login') >= 0) {
        var xhr = this;
        xhr.addEventListener('load', function () {
          try {
            var j = JSON.parse(xhr.responseText);
            if (j && j.data && j.data.tokenKey) { token = j.data.tokenKey; emit(); }
          } catch (e) {}
        });
      }
    } catch (e) {}
    return send.apply(this, arguments);
  };
  if (window.fetch) {
    var of = window.fetch;
    window.fetch = function (input, init) {
      var url = typeof input === 'string' ? input : (input && input.url) || '';
      captureSno(url);
      var p = of.apply(this, arguments);
      if (url.indexOf('/g/admin/login') >= 0) {
        try {
          p.then(function (res) {
            res.clone().json().then(function (j) {
              if (j && j.data && j.data.tokenKey) { token = j.data.tokenKey; emit(); }
            });
          });
        } catch (e) {}
      }
      return p;
    };
  }
  setInterval(function () {
    try {
      var t = sessionStorage.getItem('open_Platform_User');
      if (t) { token = t; emit(); }
    } catch (e) {}
  }, 250);
})();
"#;

fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn workbench_url(token: &str, sno: &str, app_id: &str, redirect_uri: &str) -> String {
    format!(
        "{WORKBENCH_BASE}?token={}&sno={}&orgId=2001&appId={}&state=2222&redirectUri={}",
        pct_encode(token.trim()),
        pct_encode(sno.trim()),
        pct_encode(app_id),
        pct_encode(redirect_uri),
    )
}

/// Expiry errors are retried once with a fresh session before being surfaced,
/// so a stale cookie or flaky redirect does not look like a dead token.
const TOKEN_EXPIRED: &str = "token 已失效，请在设置里更新换票 URL";
const SESSION_EXPIRED: &str = "会话再次失效";

fn is_expired(msg: &str) -> bool {
    msg == TOKEN_EXPIRED || msg == SESSION_EXPIRED
}

/// jwglxt answers 901 (empty body) when the school session is missing or
/// stale; treat it like the other expired-session statuses so the caller
/// rebuilds the session from the token instead of surfacing `HTTP 901`.
fn is_session_expired_status(code: u16) -> bool {
    matches!(code, 401 | 403 | 404 | 901)
}

const PERIOD_START: [&str; 12] = [
    "08:20", "09:15", "10:20", "11:15", "14:00", "14:55",
    "15:50", "16:45", "18:30", "19:25", "20:20", "21:15",
];

/// Where to look for work/oauth37.txt and captured traffic.
/// Override with OHMYFUSTAR_DIR when the project lives elsewhere.
fn repo_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OHMYFUSTAR_DIR") {
        return PathBuf::from(dir);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // Timetable/desktop/src-tauri -> shared workspace root (OhMyFuStar/).
    manifest
        .ancestors()
        .nth(3)
        .map(Path::to_path_buf)
        .unwrap_or(manifest)
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Config {
    oauth_url: String,
    /// Unified-auth (org.app) session cookies from the last SSO login.
    sso_cookie: String,
    xnm: String,
    xqm: String,
    cache_json: String,
    cache_week: u32,
    cache_week1: String,
    cache_sem_xnm: String,
    cache_sem_xqm: String,
    cache_detected: String,
    cache_time: u64,
    reminder_enabled: bool,
    reminder_first: i64,
    reminder_second: i64,
    reminder_fired: Vec<String>,
    autostart: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            oauth_url: String::new(),
            sso_cookie: String::new(),
            xnm: String::new(),
            xqm: String::new(),
            cache_json: String::new(),
            cache_week: 1,
            cache_week1: String::new(),
            cache_sem_xnm: String::new(),
            cache_sem_xqm: String::new(),
            cache_detected: String::new(),
            cache_time: 0,
            reminder_enabled: true,
            reminder_first: 45,
            reminder_second: 23,
            reminder_fired: Vec::new(),
            autostart: true,
        }
    }
}

struct Inner {
    client: reqwest::blocking::Client,
    config: Mutex<Config>,
    config_path: PathBuf,
    session_ready: Mutex<bool>,
    page_html: Mutex<String>,
    session_cookie: Mutex<Option<String>>,
    sso_pending: Mutex<bool>,
    tray_available: Mutex<bool>,
}

#[derive(Clone)]
struct AppState {
    inner: Arc<Inner>,
}

#[derive(Serialize)]
struct StatePayload {
    oauth_set: bool,
    workbench_token: bool,
    /// True when the org.app session is stored, i.e. an expired jwglxt cookie
    /// can be renewed without scanning again.
    sso_saved: bool,
    xnm: String,
    xqm: String,
    detected: String,
    cache_json: String,
    cache_week: u32,
    cache_time: u64,
    reminder_enabled: bool,
    reminder_first: i64,
    reminder_second: i64,
    autostart: bool,
    tray_available: bool,
}

#[derive(Serialize)]
struct LoadPayload {
    week: u32,
    semester: String,
    raw_json: String,
}

enum QueryError {
    Expired,
    Other(String),
}

fn save_config(inner: &Inner, cfg: &Config) -> Result<(), String> {
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&inner.config_path, text).map_err(|e| e.to_string())
}

struct Occurrence {
    name: String,
    room: String,
    start: NaiveDateTime,
    key: String,
}

fn parse_weeks(zcd: &str) -> BTreeSet<i64> {
    let cleaned = zcd
        .replace('周', "")
        .replace('第', "")
        .replace(['(', ')', '（', '）'], "");
    let mut out = BTreeSet::new();
    for raw in cleaned.split([',', '，', '、']) {
        let mut token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let mut parity: Option<bool> = None;
        if let Some(rest) = token.strip_suffix('单') {
            parity = Some(true);
            token = rest.trim();
        } else if let Some(rest) = token.strip_suffix('双') {
            parity = Some(false);
            token = rest.trim();
        }
        if let Some((a, b)) = token.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>()) {
                for week in a..=b {
                    if parity == Some(true) && week % 2 == 0 {
                        continue;
                    }
                    if parity == Some(false) && week % 2 == 1 {
                        continue;
                    }
                    out.insert(week);
                }
            }
        } else if let Ok(week) = token.parse::<i64>() {
            out.insert(week);
        }
    }
    out
}

fn parse_start_period(jcs: &str) -> Option<i64> {
    let prefix: String = jcs
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    match prefix.split_once('-') {
        Some((a, _)) => a.parse().ok(),
        None => prefix.parse().ok(),
    }
}

fn json_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

fn build_occurrences(cfg: &Config, today: NaiveDate) -> Vec<Occurrence> {
    let Ok(json) = serde_json::from_str::<Value>(&cfg.cache_json) else {
        return Vec::new();
    };
    let Ok(week1) = NaiveDate::parse_from_str(&cfg.cache_week1, "%Y-%m-%d") else {
        return Vec::new();
    };
    let Some(list) = json.get("kbList").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let mut result = Vec::new();
    for offset in 0..7i64 {
        let date = today + chrono::Duration::days(offset);
        let week = date.signed_duration_since(week1).num_days() / 7 + 1;
        if !(1..=30).contains(&week) {
            continue;
        }
        let weekday = date.weekday().number_from_monday() as i64;
        for course in list {
            if course.get("xqj").and_then(json_i64) != Some(weekday) {
                continue;
            }
            let zcd = course.get("zcd").and_then(|v| v.as_str()).unwrap_or("");
            if !parse_weeks(zcd).contains(&week) {
                continue;
            }
            let jcs = course.get("jcs").and_then(|v| v.as_str()).unwrap_or("");
            let Some(start_period) = parse_start_period(jcs) else {
                continue;
            };
            let Some(hhmm) = PERIOD_START.get((start_period - 1) as usize) else {
                continue;
            };
            let Ok(time) =
                NaiveTime::parse_from_str(&format!("{}:00", hhmm), "%H:%M:%S")
            else {
                continue;
            };
            let name = course
                .get("kcmc")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let room = course
                .get("cdmc")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            result.push(Occurrence {
                key: format!("{}|{}|{}", date, name, start_period),
                start: NaiveDateTime::new(date, time),
                name,
                room,
            });
        }
    }
    result
}

fn reminder_body(occurrence: &Occurrence) -> String {
    if occurrence.room.is_empty() {
        occurrence.name.clone()
    } else {
        format!("{} · {}", occurrence.name, occurrence.room)
    }
}

fn send_notification(app: &tauri::AppHandle, title: &str, body: &str) {
    match app.notification().builder().title(title).body(body).show() {
        Ok(()) => eprintln!("[notify] {title} · {body}"),
        Err(err) => eprintln!("[notify] failed: {err}"),
    }
}

fn check_reminders(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let cfg = state.inner.config.lock().unwrap().clone();
    if !cfg.reminder_enabled {
        return;
    }

    let today = Local::now().date_naive();
    let now = Local::now().naive_local();

    let mut slots = vec![cfg.reminder_first, cfg.reminder_second];
    slots.retain(|value| (1..=180).contains(value));
    slots.sort_unstable_by(|a, b| b.cmp(a));
    slots.dedup();
    if slots.is_empty() {
        return;
    }

    let today_text = today.to_string();
    let mut fired: HashSet<String> = cfg.reminder_fired.iter().cloned().collect();
    fired.retain(|key| key.get(0..10).map_or(false, |date| date >= today_text.as_str()));

    let occurrences = build_occurrences(&cfg, today);
    let future: Vec<&Occurrence> = occurrences.iter().filter(|o| o.start > now).collect();

    for occurrence in &future {
        let remaining = (occurrence.start - now).num_minutes();
        if remaining <= 0 {
            continue;
        }
        let missed: Vec<i64> = slots
            .iter()
            .copied()
            .filter(|slot| remaining <= *slot)
            .collect();
        if missed.is_empty() {
            continue;
        }
        let catch_key = format!("{}|catchup", occurrence.key);
        if fired.contains(&catch_key) {
            continue;
        }
        send_notification(
            app,
            &format!("还有 {} 分钟上课", remaining),
            &reminder_body(occurrence),
        );
        fired.insert(catch_key);
        for slot in missed {
            fired.insert(format!("{}|{}", occurrence.key, slot));
        }
    }

    for occurrence in &future {
        for slot in &slots {
            let trigger = occurrence.start - chrono::Duration::minutes(*slot);
            if now < trigger || now >= occurrence.start {
                continue;
            }
            let key = format!("{}|{}", occurrence.key, slot);
            if fired.contains(&key) {
                continue;
            }
            send_notification(
                app,
                &format!("{} 分钟后上课", slot),
                &reminder_body(occurrence),
            );
            fired.insert(key);
        }
    }

    let inner = &state.inner;
    let mut cfg = inner.config.lock().unwrap();
    let mut fired_vec: Vec<String> = fired.into_iter().collect();
    fired_vec.sort();
    if cfg.reminder_fired != fired_vec {
        cfg.reminder_fired = fired_vec;
        let _ = save_config(inner, &cfg);
    }
}

fn start_reminder_loop(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        eprintln!("[reminder] loop started");
        loop {
            check_reminders(&app);
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

/// Touch the org.app session every few minutes while the tray app is running.
/// The unified-auth session has a short idle timeout; refreshing it (and the
/// derived jwglxt cookie) here keeps silent renewal working across the day.
fn keepalive_once(inner: &Arc<Inner>) -> bool {
    let (sso_cookie, oauth_url) = {
        let cfg = inner.config.lock().unwrap();
        (cfg.sso_cookie.clone(), cfg.oauth_url.clone())
    };
    if oauth_url.contains("getOauthCodeNew") {
        let stamp = chrono::Local::now().format("%m-%d %H:%M:%S");
        return match fetch_with_cookies(&oauth_url, None) {
            FetchOutcome::Ok(current, _, header)
                if current.as_str().contains("xskbcxMobile_cxTimeTableIndex")
                    && header.contains("JSESSIONID=") =>
            {
                eprintln!("[keepalive] workbench token valid at {stamp}");
                true
            }
            FetchOutcome::Expired => {
                eprintln!("[keepalive] workbench token expired at {stamp}");
                false
            }
            FetchOutcome::Network(e) => {
                eprintln!("[keepalive] workbench check failed at {stamp}: {e}");
                false
            }
            _ => {
                eprintln!("[keepalive] workbench token rejected at {stamp}");
                false
            }
        };
    }
    if sso_cookie.trim().is_empty() || !oauth_url.starts_with("cookie:") {
        return false;
    }
    let Some(cookie) = renew_jwglxt_cookie(&sso_cookie) else {
        eprintln!("[keepalive] sso session no longer valid");
        return false;
    };
    let value = format!("cookie:{cookie}");
    let mut changed = false;
    {
        let mut cfg = inner.config.lock().unwrap();
        if cfg.sso_cookie == sso_cookie && cfg.oauth_url != value {
            cfg.oauth_url = value;
            let _ = save_config(inner, &cfg);
            changed = true;
        }
    }
    if changed {
        *inner.session_ready.lock().unwrap() = false;
        *inner.page_html.lock().unwrap() = String::new();
        *inner.session_cookie.lock().unwrap() = None;
        eprintln!("[keepalive] refreshed jwglxt session");
    }
    true
}

fn start_sso_keepalive_loop(inner: Arc<Inner>) {
    std::thread::spawn(move || {
        eprintln!("[keepalive] loop started");
        std::thread::sleep(Duration::from_secs(30));
        loop {
            keepalive_once(&inner);
            std::thread::sleep(Duration::from_secs(10 * 60));
        }
    });
}

fn autostart_path() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".config/autostart/ohmyfustar.desktop"))
}

fn set_autostart(enabled: bool) -> Result<(), String> {
    let path = autostart_path().ok_or("无法确定 HOME")?;
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=OhMyFuStar\nComment=课前提醒\nExec={} --hidden\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        fs::write(&path, content).map_err(|e| e.to_string())
    } else {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn setup_tray(app: &tauri::AppHandle) -> Result<(), String> {
    let show = MenuItem::with_id(app, "show", "显示窗口", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let today = MenuItem::with_id(app, "today", "今日课程", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(app, &[&show, &today, &quit]).map_err(|e| e.to_string())?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("缺少窗口图标")?;

    TrayIconBuilder::new()
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "today" => {
                show_main(app);
                let _ = app.emit("open-tab", "today");
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn discover_oauth(dir: &Path) -> Option<String> {
    let direct = dir.join("work/oauth37.txt");
    if let Ok(text) = fs::read_to_string(&direct) {
        let url = text.trim().to_string();
        if url.contains("appId=37") {
            return Some(url);
        }
    }

    let log = dir.join("work/logcat.txt");
    if let Ok(text) = fs::read_to_string(&log) {
        let needle =
            "https://org.app.fjnu.edu.cn/workbench/member/app/getOauthCodeNew?";
        let mut last: Option<String> = None;
        for (idx, _) in text.match_indices(needle) {
            let rest = &text[idx..];
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
                .unwrap_or(rest.len());
            let candidate = &rest[..end];
            if candidate.contains("appId=37") {
                last = Some(candidate.to_string());
            }
        }
        if last.is_some() {
            return last;
        }
    }

    let capture = dir.join("work/capture");
    if let Ok(entries) = fs::read_dir(capture) {
        let mut best: Option<(SystemTime, String)> = None;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let Some(url) = value.get("url").and_then(|v| v.as_str()) else {
                continue;
            };
            if !url.contains("getOauthCodeNew") || !url.contains("appId=37") {
                continue;
            }
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if best.as_ref().map_or(true, |(t, _)| modified > *t) {
                best = Some((modified, url.to_string()));
            }
        }
        if let Some((_, url)) = best {
            return Some(url);
        }
    }

    None
}

fn open_session(inner: &Inner, oauth_url: &str) -> Result<String, String> {
    if oauth_url.starts_with("jsessionid:") || oauth_url.starts_with("cookie:") {
        let cookie = if let Some(sid) = oauth_url.strip_prefix("jsessionid:") {
            format!("JSESSIONID={}", sid.trim())
        } else {
            sanitize_cookie_header(
                oauth_url
                    .strip_prefix("cookie:")
                    .unwrap_or("")
                    .trim(),
            )
        };
        if cookie.is_empty() {
            return Err(TOKEN_EXPIRED.to_string());
        }
        *inner.session_cookie.lock().unwrap() = Some(cookie.clone());
        let response = inner
            .client
            .get(PAGE_URL)
            .header(reqwest::header::USER_AGENT, UA)
            .header(reqwest::header::COOKIE, cookie)
            .send()
            .map_err(|e| format!("网络错误: {e}"))?;
        let final_url = response.url().to_string();
        if !final_url.contains("xskbcxMobile_cxTimeTableIndex") {
            *inner.session_cookie.lock().unwrap() = None;
            return Err(TOKEN_EXPIRED.to_string());
        }
        let html = response.text().map_err(|e| e.to_string())?;
        *inner.session_ready.lock().unwrap() = true;
        *inner.page_html.lock().unwrap() = html.clone();
        return Ok(html);
    }
    *inner.session_cookie.lock().unwrap() = None;
    match fetch_with_cookies(oauth_url, None) {
        FetchOutcome::Ok(final_url, html, header) => {
            if !final_url.as_str().contains("xskbcxMobile_cxTimeTableIndex")
                || !header.contains("JSESSIONID=")
            {
                return Err(TOKEN_EXPIRED.to_string());
            }
            *inner.session_cookie.lock().unwrap() = Some(header);
            *inner.session_ready.lock().unwrap() = true;
            *inner.page_html.lock().unwrap() = html.clone();
            Ok(html)
        }
        FetchOutcome::Expired => Err(TOKEN_EXPIRED.to_string()),
        FetchOutcome::Network(msg) => Err(format!("网络错误: {msg}")),
    }
}

fn ensure_session(inner: &Inner, oauth_url: &str) -> Result<(), String> {
    if !*inner.session_ready.lock().unwrap() {
        open_session(inner, oauth_url)?;
    }
    Ok(())
}

fn query(
    inner: &Inner,
    semester: &(String, String),
    week: u32,
) -> Result<(String, Value), QueryError> {
    let form = [
        ("xnm", semester.0.as_str()),
        ("xqm", semester.1.as_str()),
        ("kblx", "1"),
        ("doType", "app"),
        ("zs", &week.to_string()),
    ];
    let mut request = inner
        .client
        .post(ENDPOINT)
        .header(reqwest::header::USER_AGENT, UA)
        .header(reqwest::header::ACCEPT, "*/*")
        .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9")
        .header("X-Requested-With", "XMLHttpRequest")
        .header(reqwest::header::ORIGIN, "https://jwglxt.fjnu.edu.cn")
        .header(reqwest::header::REFERER, PAGE_URL);
    if let Some(cookie) = inner.session_cookie.lock().unwrap().clone() {
        request = request.header(reqwest::header::COOKIE, cookie);
    }
    let response = request
        .form(&form)
        .send()
        .map_err(|e| QueryError::Other(format!("网络错误: {e}")))?;
    let status = response.status();
    let text = response
        .text()
        .map_err(|e| QueryError::Other(e.to_string()))?;
    if !status.is_success() {
        if is_session_expired_status(status.as_u16()) {
            return Err(QueryError::Expired);
        }
        return Err(QueryError::Other(format!("HTTP {}", status.as_u16())));
    }
    if text.trim_start().starts_with('<') {
        return Err(QueryError::Expired);
    }
    let value: Value =
        serde_json::from_str(&text).map_err(|e| QueryError::Other(e.to_string()))?;
    if value.get("xsxx").map(|v| v.is_null()).unwrap_or(true) {
        return Err(QueryError::Expired);
    }
    Ok((text, value))
}

fn query_with_retry(
    inner: &Inner,
    oauth_url: &str,
    semester: &(String, String),
    week: u32,
) -> Result<(String, Value), String> {
    ensure_session(inner, oauth_url)?;
    match query(inner, semester, week) {
        Ok(result) => Ok(result),
        Err(QueryError::Expired) => {
            *inner.session_ready.lock().unwrap() = false;
            open_session(inner, oauth_url)?;
            query(inner, semester, week).map_err(|e| match e {
                QueryError::Expired => SESSION_EXPIRED.to_string(),
                QueryError::Other(msg) => msg,
            })
        }
        Err(QueryError::Other(msg)) => Err(msg),
    }
}

fn hidden_value(html: &str, id: &str) -> Option<String> {
    let needle = format!("id=\"{}\"", id);
    let idx = html.find(&needle)?;
    let segment = &html[idx..(idx + 300).min(html.len())];
    let v = segment.find("value=\"")?;
    let start = v + 7;
    let end = segment[start..].find('"')? + start;
    Some(segment[start..end].to_string())
}

fn parse_semester(html: &str) -> (String, String) {
    (
        hidden_value(html, "xnm_hide").unwrap_or_default(),
        hidden_value(html, "xqm_hide").unwrap_or_default(),
    )
}

fn first_date(value: &Value) -> Option<NaiveDate> {
    let raw = value
        .get("rqazcList")?
        .get(0)?
        .get("rq")?
        .as_str()?;
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()
}

fn detect_semester(
    inner: &Inner,
    oauth_url: &str,
    page: &(String, String),
    today: NaiveDate,
) -> Result<((String, String), NaiveDate), String> {
    let mut candidates: Vec<(String, String)> = vec![page.clone()];
    for q in ["3", "12", "16"] {
        candidates.push((page.0.clone(), q.to_string()));
    }
    if let Ok(year) = page.0.parse::<i32>() {
        candidates.push(((year + 1).to_string(), "3".to_string()));
    }
    candidates.dedup();

    for candidate in candidates {
        let (_, json) = match query_with_retry(inner, oauth_url, &candidate, 1) {
            Ok(result) => result,
            Err(msg) if is_expired(&msg) => return Err(msg),
            Err(_) => continue,
        };
        let Some(monday) = first_date(&json) else {
            continue;
        };
        let end = monday.checked_add_days(Days::new(140)).unwrap_or(monday);
        if today >= monday && today < end {
            return Ok((candidate, monday));
        }
    }
    Err("无法识别当前学期，请在设置里填写 xnm/xqm".to_string())
}

fn parse_period_range(jcs: &str) -> Option<(i64, i64)> {
    let digits: String = jcs
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    match digits.split_once('-') {
        Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
        None => {
            let value = digits.parse().ok()?;
            Some((value, value))
        }
    }
}

fn regular_profile(course: &Value) -> Option<(String, i64, i64, i64, String)> {
    let id = course.get("jxb_id").and_then(|v| v.as_str())?.to_string();
    let zcd = course.get("zcd").and_then(|v| v.as_str()).unwrap_or("").trim();
    if id.is_empty() || zcd.starts_with('第') {
        return None;
    }
    let (start, end) = parse_period_range(
        course.get("jcs").and_then(|v| v.as_str()).unwrap_or(""),
    )?;
    let weekday = course.get("xqj").and_then(json_i64)?;
    let room = course
        .get("cdmc")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some((id, weekday, start, end, room))
}

fn adjustment_state(
    course: &Value,
    periods: (i64, i64),
    regular: &(i64, i64, i64, String),
) -> (bool, String) {
    let (weekday, rs, re, room) = regular;
    let (start, end) = periods;
    let time_changed = course.get("xqj").and_then(json_i64) != Some(*weekday)
        || start != *rs
        || end != *re;
    let this_room = course
        .get("cdmc")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let room_changed = !this_room.is_empty() && !room.is_empty() && this_room != room;
    let note = if time_changed && room_changed {
        "时间、教室调整"
    } else if time_changed {
        "时间调整"
    } else if room_changed {
        "教室调整"
    } else {
        ""
    };
    (time_changed || room_changed, note.to_string())
}

fn annotate_adjustments(
    inner: &Inner,
    oauth_url: &str,
    semester: &(String, String),
    week: u32,
    raw: &str,
) -> String {
    let Ok(mut root) = serde_json::from_str::<Value>(raw) else {
        return raw.to_string();
    };
    let Some(list) = root.get("kbList").and_then(|v| v.as_array()).cloned() else {
        return raw.to_string();
    };

    let mut profiles: HashMap<String, (i64, i64, i64, String)> = HashMap::new();
    for course in &list {
        if let Some((id, weekday, start, end, room)) = regular_profile(course) {
            profiles.entry(id).or_insert((weekday, start, end, room));
        }
    }

    let mut unknown: HashSet<String> = HashSet::new();
    for course in &list {
        let id = course.get("jxb_id").and_then(|v| v.as_str()).unwrap_or("");
        let zcd = course.get("zcd").and_then(|v| v.as_str()).unwrap_or("").trim();
        if zcd.starts_with('第') && !id.is_empty() && !profiles.contains_key(id) {
            unknown.insert(id.to_string());
        }
    }

    if !unknown.is_empty() {
        for reference in [2u32, 8, 12, 16] {
            if reference == week {
                continue;
            }
            if unknown.iter().all(|id| profiles.contains_key(id)) {
                break;
            }
            if let Ok((_, value)) = query_with_retry(inner, oauth_url, semester, reference) {
                if let Some(array) = value.get("kbList").and_then(|v| v.as_array()) {
                    for course in array {
                        if let Some((id, weekday, start, end, room)) = regular_profile(course) {
                            profiles.entry(id).or_insert((weekday, start, end, room));
                        }
                    }
                }
            }
        }
    }

    if let Some(array) = root.get_mut("kbList").and_then(|v| v.as_array_mut()) {
        for course in array {
            let zcd = course
                .get("zcd")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let mut adjusted = false;
            let mut note = String::new();
            if zcd.starts_with('第') {
                let id = course.get("jxb_id").and_then(|v| v.as_str()).unwrap_or("");
                let periods = parse_period_range(
                    course.get("jcs").and_then(|v| v.as_str()).unwrap_or(""),
                );
                if let (Some(periods), Some(regular)) = (periods, profiles.get(id)) {
                    (adjusted, note) = adjustment_state(course, periods, regular);
                }
            }
            course["adjusted"] = serde_json::json!(adjusted);
            course["adjustNote"] = serde_json::json!(note);
        }
    }

    root.to_string()
}

fn is_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Join `name=value` pairs into a Cookie header, dropping the standalone
/// attribute tokens WebKit sometimes exposes as empty-name / empty-value
/// cookies (`=Secure`, `Path=/`, `HttpOnly`).
fn cookie_header<I>(pairs: I) -> String
where
    I: IntoIterator<Item = (String, String)>,
{
    pairs
        .into_iter()
        .filter(|(name, value)| {
            is_cookie_name(name)
                && !value.is_empty()
                && !matches!(
                    name.to_ascii_lowercase().as_str(),
                    "path" | "domain" | "expires" | "max-age" | "secure" | "httponly" | "samesite"
                )
        })
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

fn sanitize_cookie_header(raw: &str) -> String {
    cookie_header(
        raw.split([';', ','])
            .filter_map(|part| part.trim().split_once('='))
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string())),
    )
}

enum FetchOutcome {
    Ok(reqwest::Url, String, String),
    Expired,
    Network(String),
}

/// GET a URL with manual redirect following, collecting Set-Cookie headers in
/// a private jar. Returns (final URL, final HTML, cookie header for PAGE_URL).
fn fetch_with_cookies(start: &str, initial_cookie: Option<&str>) -> FetchOutcome {
    use reqwest::cookie::CookieStore;

    let jar = Arc::new(reqwest::cookie::Jar::default());
    let client = match reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(25))
        .build()
    {
        Ok(c) => c,
        Err(e) => return FetchOutcome::Network(e.to_string()),
    };
    let mut url = match reqwest::Url::parse(start) {
        Ok(u) => u,
        Err(e) => return FetchOutcome::Network(e.to_string()),
    };
    let mut initial = initial_cookie.map(|s| s.to_string());

    for _ in 0..12 {
        let mut request = client
            .get(url.clone())
            .header(reqwest::header::USER_AGENT, UA);
        if url.host_str() == Some("org.app.fjnu.edu.cn") && initial.is_some() {
            if let Some(cookie) = initial.take() {
                request = request.header(reqwest::header::COOKIE, cookie);
            }
        } else if let Some(cookies) = jar.cookies(&url) {
            if let Ok(value) = cookies.to_str() {
                request = request.header(reqwest::header::COOKIE, value.to_string());
            }
        }
        let response = match request.send() {
            Ok(r) => r,
            Err(e) => return FetchOutcome::Network(e.to_string()),
        };
        let current = response.url().clone();
        {
            let headers = response.headers();
            let mut values = headers
                .get_all(reqwest::header::SET_COOKIE)
                .iter();
            jar.set_cookies(&mut values, &current);
        }
        let status = response.status();
        if status.is_redirection() {
            let location = match response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            {
                Some(v) => v,
                None => return FetchOutcome::Network("重定向缺少 Location".to_string()),
            };
            url = match current.join(location) {
                Ok(u) => u,
                Err(e) => return FetchOutcome::Network(e.to_string()),
            };
            continue;
        }
        let path = current.path();
        let expired_page = path.contains("error.html")
            || path.contains("login_slogin")
            || path.contains("login.html");
        if !status.is_success() {
            if expired_page || is_session_expired_status(status.as_u16()) {
                return FetchOutcome::Expired;
            }
            return FetchOutcome::Network(format!("HTTP {}", status.as_u16()));
        }
        if expired_page {
            return FetchOutcome::Expired;
        }
        let body = match response.text() {
            Ok(t) => t,
            Err(e) => return FetchOutcome::Network(e.to_string()),
        };
        let jw = match reqwest::Url::parse(PAGE_URL) {
            Ok(u) => u,
            Err(e) => return FetchOutcome::Network(e.to_string()),
        };
        let header = match jar.cookies(&jw).and_then(|c| c.to_str().ok().map(str::to_string)) {
            Some(raw) => cookie_header(
                raw.split(';')
                    .filter_map(|part| part.trim().split_once('='))
                    .map(|(name, value)| (name.trim().to_string(), value.trim().to_string())),
            ),
            None => String::new(),
        };
        return FetchOutcome::Ok(current, body, header);
    }
    FetchOutcome::Network("重定向次数过多".to_string())
}

/// Re-authorize appId=37 with the stored org.app session and return the new
/// jwglxt cookie header.
fn renew_jwglxt_cookie(sso_cookie: &str) -> Option<String> {
    if sso_cookie.trim().is_empty() {
        return None;
    }
    let url = "https://org.app.fjnu.edu.cn/openplatform/oauth3/authorize\
        ?appId=37\
        &redirectUri=https%3A%2F%2Fjwglxt.fjnu.edu.cn%2Fjwglxt%2Fauth%2Fauth_cxKbxs.html\
        &responseType=code&scope=user_info&state=renew";
    match fetch_with_cookies(url, Some(sso_cookie.trim())) {
        FetchOutcome::Ok(current, _, header)
            if current.as_str().contains("xskbcxMobile_cxTimeTableIndex")
                && header.contains("JSESSIONID=") =>
        {
            Some(header)
        }
        _ => None,
    }
}

/// Turn the open-platform tokenKey + sno from an SSO scan into a workbench
/// URL and verify that it actually mints a usable timetable session.
fn exchange_workbench_token(token: &str, sno: &str) -> Option<String> {
    if token.trim().is_empty() || sno.trim().is_empty() {
        return None;
    }
    let url = workbench_url(
        token,
        sno,
        "37",
        "https://jwglxt.fjnu.edu.cn/jwglxt/auth/auth_cxKbxs.html",
    );
    match fetch_with_cookies(&url, None) {
        FetchOutcome::Ok(current, _, header)
            if current.as_str().contains("xskbcxMobile_cxTimeTableIndex")
                && header.contains("JSESSIONID=") =>
        {
            Some(url)
        }
        _ => None,
    }
}

fn load_impl(inner: &Arc<Inner>, forced_week: Option<u32>) -> Result<LoadPayload, String> {
    match load_once(inner, forced_week) {
        Err(msg) if is_expired(&msg) => {
            // The token may just have failed transiently (stale cookie, flaky
            // redirect). Rebuild the session and try once more before telling
            // the user to re-import the token.
            eprintln!("token unusable ({msg}), trying silent renewal");
            let cfg = inner.config.lock().unwrap().clone();
            if let Some(cookie) = renew_jwglxt_cookie(&cfg.sso_cookie) {
                let value = format!("cookie:{cookie}");
                {
                    let mut updated = cfg.clone();
                    updated.oauth_url = value;
                    *inner.config.lock().unwrap() = updated;
                }
                *inner.session_ready.lock().unwrap() = false;
                *inner.page_html.lock().unwrap() = String::new();
                match load_once(inner, forced_week) {
                    // load_once saved the refreshed oauth_url on success.
                    Ok(payload) => return Ok(payload),
                    Err(e) => {
                        eprintln!("renewal did not help: {e}");
                        // Keep the previous credential so a transient failure
                        // does not overwrite it with an unauthenticated session.
                        *inner.config.lock().unwrap() = cfg.clone();
                        *inner.session_ready.lock().unwrap() = false;
                        *inner.page_html.lock().unwrap() = String::new();
                    }
                }
            }
            eprintln!("token unusable ({msg}), retrying from scratch");
            *inner.session_ready.lock().unwrap() = false;
            *inner.page_html.lock().unwrap() = String::new();
            let retry = load_once(inner, forced_week);
            if retry.is_err() && !cfg.sso_cookie.trim().is_empty() {
                return Err(
                    "自动续期失败：统一认证会话可能已过期，请重新扫码或更新换票 URL"
                        .to_string(),
                );
            }
            retry
        }
        other => other,
    }
}

fn load_once(inner: &Arc<Inner>, forced_week: Option<u32>) -> Result<LoadPayload, String> {
    let mut cfg = inner.config.lock().unwrap().clone();
    if cfg.oauth_url.is_empty() {
        if let Some(url) = discover_oauth(&repo_dir()) {
            cfg.oauth_url = url;
            *inner.config.lock().unwrap() = cfg.clone();
            save_config(inner, &cfg)?;
        } else {
            return Err("还没有 token，请在设置里粘贴换票 URL".to_string());
        }
    }

    let today = Local::now().date_naive();
    let override_set = !cfg.xnm.is_empty() && !cfg.xqm.is_empty();

    let cached = if !override_set && !cfg.cache_week1.is_empty() {
        NaiveDate::parse_from_str(&cfg.cache_week1, "%Y-%m-%d")
            .ok()
            .map(|monday| (monday, (cfg.cache_sem_xnm.clone(), cfg.cache_sem_xqm.clone())))
            .filter(|(monday, _)| {
                let end = monday.checked_add_days(Days::new(140)).unwrap_or(*monday);
                today >= *monday && today < end
            })
    } else {
        None
    };

    if cached.is_none() || !*inner.session_ready.lock().unwrap() {
        open_session(inner, &cfg.oauth_url)?;
    }

    let (semester, week1) = if let Some((monday, sem)) = cached {
        (sem, monday)
    } else if override_set {
        let (_, json) = query_with_retry(inner, &cfg.oauth_url, &(cfg.xnm.clone(), cfg.xqm.clone()), 1)?;
        let monday = first_date(&json).ok_or("无法读取第 1 周日期")?;
        ((cfg.xnm.clone(), cfg.xqm.clone()), monday)
    } else {
        let page = {
            let html = inner.page_html.lock().unwrap().clone();
            if html.is_empty() {
                open_session(inner, &cfg.oauth_url)?;
                inner.page_html.lock().unwrap().clone()
            } else {
                html
            }
        };
        detect_semester(inner, &cfg.oauth_url, &parse_semester(&page), today)?
    };

    let days = today.signed_duration_since(week1).num_days();
    let computed_week = (days / 7 + 1).clamp(1, 30) as u32;
    let week = forced_week.unwrap_or(computed_week);

    let (raw, json) = query_with_retry(inner, &cfg.oauth_url, &semester, week)?;
    let annotated = annotate_adjustments(inner, &cfg.oauth_url, &semester, week, &raw);
    let xs = json.get("xsxx").cloned().unwrap_or(Value::Null);
    let year = xs.get("XNMC").and_then(|v| v.as_str()).unwrap_or("");
    let term = xs.get("XQMMC").and_then(|v| v.as_str()).unwrap_or("");
    let detected = format!("{} 第{}学期", year, term);

    cfg.cache_sem_xnm = semester.0.clone();
    cfg.cache_sem_xqm = semester.1.clone();
    cfg.cache_week1 = week1.to_string();
    cfg.cache_json = annotated.clone();
    cfg.cache_week = week;
    cfg.cache_detected = detected.clone();
    cfg.cache_time = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    *inner.config.lock().unwrap() = cfg.clone();
    save_config(inner, &cfg)?;

    Ok(LoadPayload {
        week,
        semester: detected,
        raw_json: annotated,
    })
}

#[tauri::command]
fn get_state(state: tauri::State<AppState>) -> StatePayload {
    let cfg = state.inner.config.lock().unwrap().clone();
    let sso_saved = !cfg.sso_cookie.trim().is_empty();
    StatePayload {
        oauth_set: !cfg.oauth_url.is_empty(),
        workbench_token: cfg.oauth_url.contains("getOauthCodeNew"),
        sso_saved,
        xnm: cfg.xnm,
        xqm: cfg.xqm,
        detected: cfg.cache_detected,
        cache_json: cfg.cache_json,
        cache_week: cfg.cache_week,
        cache_time: cfg.cache_time,
        reminder_enabled: cfg.reminder_enabled,
        reminder_first: cfg.reminder_first,
        reminder_second: cfg.reminder_second,
        autostart: cfg.autostart,
        tray_available: *state.inner.tray_available.lock().unwrap(),
    }
}

#[tauri::command]
async fn load_timetable(
    state: tauri::State<'_, AppState>,
    week: Option<u32>,
) -> Result<LoadPayload, String> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || load_impl(&inner, week))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn save_settings(
    state: tauri::State<AppState>,
    oauth_url: String,
    xnm: String,
    xqm: String,
) -> Result<(), String> {
    let inner = &state.inner;
    let mut cfg = inner.config.lock().unwrap();
    let new_url = oauth_url.trim().to_string();
    // The field is intentionally blank when the dialog opens (it holds a
    // credential), so an empty value means "keep the current token".
    if !new_url.is_empty() {
        if new_url != cfg.oauth_url {
            // A different session source may be another account; drop the old
            // SSO session so renewal cannot resurrect it.
            cfg.sso_cookie.clear();
        }
        cfg.oauth_url = new_url;
    }
    cfg.xnm = xnm.trim().to_string();
    cfg.xqm = xqm.trim().to_string();
    *inner.session_cookie.lock().unwrap() = None;
    *inner.session_ready.lock().unwrap() = false;
    save_config(inner, &cfg)
}

#[tauri::command]
fn save_reminder_settings(
    state: tauri::State<AppState>,
    enabled: bool,
    first: i64,
    second: i64,
    autostart: bool,
) -> Result<(), String> {
    let inner = &state.inner;
    {
        let mut cfg = inner.config.lock().unwrap();
        cfg.reminder_enabled = enabled;
        cfg.reminder_first = first.clamp(1, 180);
        cfg.reminder_second = second.clamp(1, 180);
        cfg.autostart = autostart;
        save_config(inner, &cfg)?;
    }
    set_autostart(autostart)?;
    Ok(())
}

#[tauri::command]
fn open_sso_login(app: tauri::AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    *state.inner.sso_pending.lock().unwrap() = true;
    if let Some(window) = app.get_webview_window("sso") {
        let _ = window.set_focus();
        return Ok(());
    }
    let url = tauri::Url::parse(
        "https://org.app.fjnu.edu.cn/openplatform/oauth3/authorize\
         ?appId=37\
         &redirectUri=https%3A%2F%2Fjwglxt.fjnu.edu.cn%2Fjwglxt%2Fauth%2Fauth_cxKbxs.html\
         &responseType=code&scope=user_info&state=ohmyfustar",
    )
    .map_err(|e| e.to_string())?;
    let nav_app = app.clone();
    tauri::WebviewWindowBuilder::new(&app, "sso", WebviewUrl::External(url))
        .title("福Star 官方 SSO 登录")
        .inner_size(460.0, 820.0)
        .initialization_script(SSO_CAPTURE_SCRIPT)
        .on_navigation(move |url| {
            if url.host_str() != Some(SSO_CAPTURE_HOST) {
                return true;
            }
            let mut token = String::new();
            let mut sno = String::new();
            if let Some(query) = url.query() {
                for pair in query.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        let decoded = pct_decode(v);
                        match k {
                            "token" => token = decoded,
                            "sno" => sno = decoded,
                            _ => {}
                        }
                    }
                }
            }
            if token.is_empty() || sno.is_empty() {
                return false;
            }
            let sso_app = nav_app.clone();
            {
                let state = sso_app.state::<AppState>();
                let mut pending = state.inner.sso_pending.lock().unwrap();
                if !*pending {
                    return false;
                }
                *pending = false;
            }
            std::thread::spawn(move || {
                let inner = sso_app.state::<AppState>().inner.clone();
                if let Some(workbench) = exchange_workbench_token(&token, &sno) {
                    {
                        let mut cfg = inner.config.lock().unwrap();
                        cfg.oauth_url = workbench;
                        cfg.sso_cookie.clear();
                        let _ = save_config(&inner, &cfg);
                    }
                    *inner.session_ready.lock().unwrap() = false;
                    *inner.page_html.lock().unwrap() = String::new();
                    *inner.session_cookie.lock().unwrap() = None;
                    eprintln!("[sso] workbench token exchanged");
                    let _ = sso_app.emit("sso-done", ());
                } else {
                    eprintln!("[sso] workbench token exchange failed");
                    let _ = sso_app.emit(
                        "sso-failed",
                        "SSO 登录失败：换取工作台 token 失败，请重新扫码".to_string(),
                    );
                }
                if let Some(window) = sso_app.get_webview_window("sso") {
                    let _ = window.close();
                }
            });
            false
        })
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn pct_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&String::from_utf8_lossy(&bytes[i + 1..i + 3]), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[tauri::command]
fn import_from_repo(state: tauri::State<AppState>) -> Result<String, String> {
    let url = discover_oauth(&repo_dir())
        .ok_or_else(|| "项目里没找到换票 URL，先运行抓包或打开一次课表".to_string())?;
    let inner = &state.inner;
    let mut cfg = inner.config.lock().unwrap();
    if cfg.oauth_url != url {
        // Another account's capture: never renew with the old SSO session.
        cfg.sso_cookie.clear();
    }
    cfg.oauth_url = url.clone();
    save_config(inner, &cfg)?;
    Ok(url)
}

#[derive(Serialize)]
struct TokenPayload {
    url: String,
    svg: String,
}

#[tauri::command]
fn token_qr(state: tauri::State<AppState>) -> Result<TokenPayload, String> {
    let url = {
        let cfg = state.inner.config.lock().unwrap();
        cfg.oauth_url.clone()
    };
    if url.is_empty() {
        return Err("还没有 token".to_string());
    }
    let code = qrcode::QrCode::new(url.as_bytes()).map_err(|e| e.to_string())?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .build();
    Ok(TokenPayload { url, svg })
}

#[tauri::command]
fn log_from_js(msg: String) {
    eprintln!("[js] {msg}");
}

fn headless() {
    if std::env::args().any(|arg| arg == "--qr") {
        let path = std::env::var("HOME")
            .map(|h| PathBuf::from(h).join(".config/dev.ohmyfustar.desktop/config.json"))
            .unwrap();
        let cfg: Config = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if cfg.oauth_url.is_empty() {
            eprintln!("error: no token in {path:?}");
            std::process::exit(1);
        }
        let code = qrcode::QrCode::new(cfg.oauth_url.as_bytes()).expect("qr");
        let svg = code
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(240, 240)
            .quiet_zone(true)
            .build();
        println!("qr ok url_len={} svg_len={}", cfg.oauth_url.len(), svg.len());
        return;
    }

    let path = std::env::temp_dir().join("ohmyfustar-headless.json");
    let cfg: Config = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let jar = reqwest::cookie::Jar::default();
    let client = reqwest::blocking::Client::builder()
        .cookie_provider(Arc::new(jar))
        .timeout(Duration::from_secs(25))
        .build()
        .expect("client");
    let inner = Arc::new(Inner {
        client,
        config: Mutex::new(cfg),
        config_path: path,
        session_ready: Mutex::new(false),
        page_html: Mutex::new(String::new()),
        session_cookie: Mutex::new(None),
        sso_pending: Mutex::new(false),
        tray_available: Mutex::new(false),
    });
    match load_impl(&inner, None) {
        Ok(payload) => println!(
            "ok week={} semester={} bytes={}",
            payload.week,
            payload.semester,
            payload.raw_json.len()
        ),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}

fn main() {
    if std::env::args()
        .skip(1)
        .any(|arg| arg == "--headless" || arg == "--qr")
    {
        headless();
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .on_page_load(|webview, payload| {
            let url = payload.url();
            eprintln!(
                "[page] {} {:?}",
                url.as_str().split('?').next().unwrap_or(""),
                payload.event()
            );
            if webview.label() != "sso" || url.host_str() != Some("jwglxt.fjnu.edu.cn") {
                return;
            }
            if !url
                .as_str()
                .contains("xskbcxMobile_cxTimeTableIndex")
            {
                return;
            }
            // The page bypassed our token capture (for example an old silent
            // SSO session). Without tokenKey we cannot exchange a workbench
            // token, so fail explicitly instead of saving a short-lived cookie.
            let app = webview.app_handle();
            let state = app.state::<AppState>();
            let mut pending = state.inner.sso_pending.lock().unwrap();
            if !*pending {
                return;
            }
            *pending = false;
            drop(pending);
            let _ = app.emit(
                "sso-failed",
                "SSO 登录失败：未获取到工作台 token，请重新扫码".to_string(),
            );
            if let Some(window) = app.get_webview_window("sso") {
                let _ = window.close();
            }
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // The SSO helper window must be allowed to close normally.
                if window.label() == "sso" {
                    let state = window.app_handle().state::<AppState>();
                    let mut pending = state.inner.sso_pending.lock().unwrap();
                    if *pending {
                        *pending = false;
                        let _ = window.app_handle().emit("sso-cancelled", ());
                    }
                    return;
                }
                let state = window.app_handle().state::<AppState>();
                let tray_available = *state.inner.tray_available.lock().unwrap();
                if tray_available {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let config_path = dir.join("config.json");
            let cfg: Config = fs::read_to_string(&config_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();

            let jar = reqwest::cookie::Jar::default();
            let client = reqwest::blocking::Client::builder()
                .cookie_provider(Arc::new(jar))
                .timeout(Duration::from_secs(25))
                .build()
                .map_err(|e| e.to_string())?;

            app.manage(AppState {
                inner: Arc::new(Inner {
                    client,
                    config: Mutex::new(cfg),
                    config_path,
                    session_ready: Mutex::new(false),
                    page_html: Mutex::new(String::new()),
                    session_cookie: Mutex::new(None),
                    sso_pending: Mutex::new(false),
                    tray_available: Mutex::new(false),
                }),
            });

            let tray_ok = match setup_tray(app.handle()) {
                Ok(()) => true,
                Err(err) => {
                    eprintln!("[tray] {err}");
                    false
                }
            };
            {
                let state = app.state::<AppState>();
                *state.inner.tray_available.lock().unwrap() = tray_ok;
                let autostart = state.inner.config.lock().unwrap().autostart;
                if let Err(err) = set_autostart(autostart) {
                    eprintln!("[autostart] {err}");
                }
            }
            // Boot-time launch (`--hidden`) folds straight into the tray; if the
            // tray could not be created, show the window so the app is reachable.
            let start_hidden = std::env::args().skip(1).any(|arg| arg == "--hidden");
            if start_hidden && tray_ok {
                eprintln!("[startup] launched hidden to tray");
            } else {
                show_main(app.handle());
            }
            start_reminder_loop(app.handle().clone());
            let inner = app.state::<AppState>().inner.clone();
            start_sso_keepalive_loop(inner);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            load_timetable,
            save_settings,
            save_reminder_settings,
            import_from_repo,
            open_sso_login,
            token_qr,
            log_from_js
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn regular() -> (i64, i64, i64, String) {
        (3, 1, 2, "散打馆".to_string())
    }

    #[test]
    fn detects_moved_slot_from_string_weekday() {
        let course = json!({"xqj": "7", "jcs": "7-8节", "cdmc": "散打馆"});
        let periods = parse_period_range("7-8节").unwrap();
        let (adjusted, note) = adjustment_state(&course, periods, &regular());
        assert!(adjusted);
        assert_eq!(note, "时间调整");
    }

    #[test]
    fn detects_changed_room() {
        let course = json!({"xqj": "3", "jcs": "1-2节", "cdmc": "户外"});
        let periods = parse_period_range("1-2节").unwrap();
        let (adjusted, note) = adjustment_state(&course, periods, &regular());
        assert!(adjusted);
        assert_eq!(note, "教室调整");
    }

    #[test]
    fn ignores_unchanged_slot_and_room() {
        let course = json!({"xqj": "3", "jcs": "1-2节", "cdmc": "散打馆"});
        let periods = parse_period_range("1-2节").unwrap();
        let (adjusted, note) = adjustment_state(&course, periods, &regular());
        assert!(!adjusted);
        assert_eq!(note, "");
    }

    #[test]
    fn http_901_counts_as_expired_session() {
        assert!(is_session_expired_status(401));
        assert!(is_session_expired_status(403));
        assert!(is_session_expired_status(404));
        assert!(is_session_expired_status(901));
        assert!(!is_session_expired_status(500));
    }

    #[test]
    fn old_config_without_sso_cookie_still_loads() {
        let cfg: Config = serde_json::from_value(json!({
            "oauth_url": "cookie:a=b",
            "xnm": "2025",
            "xqm": "12",
        }))
        .unwrap();
        assert_eq!(cfg.oauth_url, "cookie:a=b");
        assert!(cfg.sso_cookie.is_empty());
    }

    #[test]
    fn renewal_without_sso_cookie_is_a_noop() {
        assert!(renew_jwglxt_cookie("").is_none());
        assert!(renew_jwglxt_cookie("   ").is_none());
    }

    #[test]
    fn cookie_header_drops_webkit_attribute_tokens() {
        let raw = "=Secure; Path=/; JSESSIONID=abc; SF_cookie_3=def; HttpOnly; Secure";
        assert_eq!(
            sanitize_cookie_header(raw),
            "JSESSIONID=abc; SF_cookie_3=def"
        );
    }

    #[test]
    fn path_scoped_jsessionid_is_only_visible_under_jwglxt() {
        use reqwest::cookie::{CookieStore, Jar};
        let jar = Jar::default();
        let auth_url =
            reqwest::Url::parse("https://jwglxt.fjnu.edu.cn/jwglxt/auth/auth_cxKbxs.html").unwrap();
        jar.add_cookie_str("JSESSIONID=abc; Path=/jwglxt; HttpOnly", &auth_url);
        let root = reqwest::Url::parse("https://jwglxt.fjnu.edu.cn/").unwrap();
        assert!(jar.cookies(&root).is_none());
        let page = reqwest::Url::parse(PAGE_URL).unwrap();
        assert!(jar
            .cookies(&page)
            .and_then(|v| v.to_str().ok().map(str::to_string))
            .unwrap()
            .contains("JSESSIONID=abc"));
    }
}
