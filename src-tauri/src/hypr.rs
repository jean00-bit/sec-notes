//! Hyprland integration via `hyprctl` (args only, never a shell string).
use crate::local::Geometry;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::process::Command;

/// Window titles show in Omarchy's bar, so they are readable, but they are also how the
/// pollers find our windows in `hyprctl clients`: the list is matched exactly, notes by this
/// prefix (which the list title is not long enough to match).
pub const NOTE_TITLE_PREFIX: &str = "Sec Notes · nota ";
pub const LIST_TITLE: &str = "Sec Notes";

/// monitor id -> name, from `hyprctl -j monitors`.
pub fn parse_monitor_names(monitors_json: &str) -> HashMap<i64, String> {
    let mut out = HashMap::new();
    if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(monitors_json) {
        for m in a {
            if let (Some(id), Some(name)) = (m["id"].as_i64(), m["name"].as_str()) {
                out.insert(id, name.to_string());
            }
        }
    }
    out
}

/// monitor name -> (x, y, w, h) in layout coordinates. Hyprland reports `width`/`height` in
/// physical pixels, so they are divided by the monitor `scale` (1 if missing or invalid).
pub fn parse_monitor_rects(monitors_json: &str) -> HashMap<String, (i32, i32, i32, i32)> {
    let mut out = HashMap::new();
    if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(monitors_json) {
        for m in a {
            let Some(name) = m["name"].as_str() else { continue };
            let n = |k: &str| m[k].as_f64().map(|v| v.round() as i32);
            let (Some(x), Some(y), Some(pw), Some(ph)) = (n("x"), n("y"), n("width"), n("height")) else {
                continue;
            };
            let scale = m["scale"].as_f64().filter(|s| *s > 0.0).unwrap_or(1.0);
            let w = (pw as f64 / scale).round() as i32;
            let h = (ph as f64 / scale).round() as i32;
            // Odd transforms (90/270 degrees, flipped variants) rotate the panel: swap.
            let rotated = m["transform"].as_i64().is_some_and(|t| t % 2 != 0);
            let (w, h) = if rotated { (h, w) } else { (w, h) };
            out.insert(name.to_string(), (x, y, w, h));
        }
    }
    out
}

/// (title, address, geometry) of clients whose title starts with `title_prefix`.
pub fn parse_clients(
    clients_json: &str,
    monitor_names: &HashMap<i64, String>,
    title_prefix: &str,
) -> Vec<(String, String, Geometry)> {
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(clients_json) else {
        return vec![];
    };
    a.iter()
        .filter_map(|c| {
            let title = c["title"].as_str()?;
            if !title.starts_with(title_prefix) {
                return None;
            }
            let address = c["address"].as_str()?;
            let n = |v: &Value, i: usize| v.get(i)?.as_i64().and_then(|x| i32::try_from(x).ok());
            let g = Geometry {
                workspace: c["workspace"]["name"].as_str()?.to_string(),
                monitor: c["monitor"]
                    .as_i64()
                    .and_then(|id| monitor_names.get(&id).cloned())
                    .unwrap_or_default(),
                x: n(&c["at"], 0)?,
                y: n(&c["at"], 1)?,
                w: n(&c["size"], 0)?,
                h: n(&c["size"], 1)?,
            };
            Some((title.to_string(), address.to_string(), g))
        })
        .collect()
}

/// Same rule as omarchy-hyprland-session-locked.
pub fn parse_locked(monitors_json: &str) -> Option<bool> {
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(monitors_json) else {
        return None;
    };
    let has = |m: &Value, s: &str| {
        m["solitaryBlockedBy"]
            .as_array()
            .is_some_and(|b| b.iter().any(|x| x.as_str() == Some(s)))
    };
    if a.iter().any(|m| has(m, "LOCK")) {
        Some(true)
    } else if a.iter().any(|m| !has(m, "WORKSPACE")) {
        Some(false)
    } else {
        None
    }
}

pub(crate) fn valid_address(a: &str) -> bool {
    a.strip_prefix("0x")
        .is_some_and(|h| !h.is_empty() && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

pub(crate) fn valid_workspace(w: &str) -> bool {
    !w.is_empty() && !w.chars().any(|c| c == '"' || c == '\\' || c == ',' || c.is_control())
}

pub(crate) fn lua_workspace_cmd(a: &str, ws: &str) -> String {
    format!(r#"hl.dsp.window.move({{ window = "address:{a}", workspace = "{ws}", follow = false }})"#)
}
pub(crate) fn lua_move_cmd(a: &str, x: i32, y: i32) -> String {
    format!(r#"hl.dsp.window.move({{ window = "address:{a}", x = {x}, y = {y} }})"#)
}
pub(crate) fn lua_resize_cmd(a: &str, w: i32, h: i32) -> String {
    format!(r#"hl.dsp.window.resize({{ window = "address:{a}", x = {w}, y = {h} }})"#)
}
pub(crate) fn lua_focus_cmd(a: &str) -> String {
    format!(r#"hl.dsp.focus({{ window = "address:{a}" }})"#)
}
pub(crate) fn classic_workspace_cmd(a: &str, ws: &str) -> String {
    format!("movetoworkspacesilent {ws},address:{a}")
}
pub(crate) fn classic_move_cmd(a: &str, x: i32, y: i32) -> String {
    format!("movewindowpixel exact {x} {y},address:{a}")
}
pub(crate) fn classic_resize_cmd(a: &str, w: i32, h: i32) -> String {
    format!("resizewindowpixel exact {w} {h},address:{a}")
}
pub(crate) fn classic_focus_cmd(a: &str) -> String {
    format!("focuswindow address:{a}")
}

fn dispatch_ok(arg: &str) -> bool {
    Command::new("hyprctl")
        .args(["dispatch", arg])
        .output()
        .map(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("error"))
        .unwrap_or(false)
}

/// Lua dispatcher first, classic one if it fails. True if either succeeded.
fn dispatch(lua: &str, classic: &str) -> bool {
    dispatch_ok(lua) || dispatch_ok(classic)
}

/// Names of the workspaces that currently exist, from `hyprctl -j workspaces`.
pub fn parse_workspace_names(workspaces_json: &str) -> HashSet<String> {
    match serde_json::from_str::<Value>(workspaces_json) {
        Ok(Value::Array(a)) => a.iter().filter_map(|w| w["name"].as_str().map(String::from)).collect(),
        _ => HashSet::new(),
    }
}

pub(crate) fn valid_monitor(m: &str) -> bool {
    !m.is_empty() && !m.chars().any(|c| matches!(c, '"' | '\\' | ',' | ' ') || c.is_control())
}

pub(crate) fn classic_ws_to_monitor_cmd(ws: &str, monitor: &str) -> String {
    format!("moveworkspacetomonitor {ws} {monitor}")
}

/// Restores workspace, position and size. True if every dispatch succeeded.
/// x/y are global layout coordinates, the same space `hyprctl clients` `at` reports,
/// which `movewindowpixel exact` and Lua `window.move` expect.
pub fn place_window(address: &str, g: &Geometry) -> bool {
    if !valid_address(address) || !valid_workspace(&g.workspace) {
        return false;
    }
    // A workspace that no longer exists would be created on the wrong monitor.
    let ws_missing = !g.workspace.starts_with("special:")
        && hyprctl_json(&["workspaces"]).is_some_and(|j| !parse_workspace_names(&j).contains(&g.workspace));
    let mut ok = dispatch(&lua_workspace_cmd(address, &g.workspace), &classic_workspace_cmd(address, &g.workspace));
    if ws_missing && valid_monitor(&g.monitor) {
        let connected = hyprctl_json(&["monitors"])
            .is_some_and(|j| parse_monitor_names(&j).values().any(|n| *n == g.monitor));
        if connected {
            let _ = dispatch_ok(&classic_ws_to_monitor_cmd(&g.workspace, &g.monitor));
        }
    }
    // Resize before moving: Hyprland resizes a floating window around its centre, so a
    // resize after the move would shift it by half the size change.
    if g.w > 0 && g.h > 0 {
        ok &= dispatch(&lua_resize_cmd(address, g.w, g.h), &classic_resize_cmd(address, g.w, g.h));
    }
    ok &= dispatch(&lua_move_cmd(address, g.x, g.y), &classic_move_cmd(address, g.x, g.y));
    ok
}

/// Lua for a window rule that maps the window titled exactly `title` already at `g` (size,
/// position relative to `monitor_xy`, and workspace when `with_workspace`), so a note opens
/// in place instead of appearing elsewhere and jumping. Same `name` replaces the rule.
/// None when the title or workspace has characters this quoting does not handle.
pub(crate) fn lua_place_rule(
    name: &str,
    title: &str,
    g: &Geometry,
    monitor_xy: (i32, i32),
    with_workspace: bool,
) -> Option<String> {
    if !valid_workspace(&g.workspace) {
        return None;
    }
    let pattern = lua_title_pattern(title)?;
    let (x, y) = (g.x - monitor_xy.0, g.y - monitor_xy.1);
    let ws = if with_workspace { format!(r#", workspace = "{} silent""#, g.workspace) } else { String::new() };
    Some(format!(
        r#"hl.window_rule({{ name = "{name}", match = {{ class = "^(sec-notes)$", title = "{pattern}" }}, float = true, size = "{} {}", move = "{x} {y}"{ws} }})"#,
        g.w, g.h
    ))
}

/// Exact-title regex for a Lua string: regex-escaped, then the backslashes doubled again for
/// Lua. None when the title has characters this quoting does not handle.
fn lua_title_pattern(title: &str) -> Option<String> {
    if title.chars().any(|c| c == '"' || c == '\\' || c.is_control()) {
        return None;
    }
    let mut pattern = String::from("^");
    for c in title.chars() {
        if "\\.^$|?*+()[]{}".contains(c) {
            pattern.push_str("\\\\");
        }
        pattern.push(c);
    }
    pattern.push('$');
    Some(pattern)
}

/// Name of the placement rule of the window titled `title`.
fn place_rule_name(title: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("sec-notes-place-{}", &hex::encode(Sha256::digest(title.as_bytes()))[..12])
}

/// Lua that redefines the placement rule `name` to only float the window, so the place it
/// carried no longer applies to later windows with that title.
pub(crate) fn lua_clear_place_rule(name: &str, title: &str) -> Option<String> {
    let pattern = lua_title_pattern(title)?;
    Some(format!(
        r#"hl.window_rule({{ name = "{name}", match = {{ class = "^(sec-notes)$", title = "{pattern}" }}, float = true }})"#
    ))
}

/// Neutralizes the placement rule of `title` once its window has mapped: the rule is meant
/// for that one opening, not to remember the place for the next one.
pub fn clear_place_rule(title: &str) -> bool {
    let Some(lua) = lua_clear_place_rule(&place_rule_name(title), title) else { return false };
    eval_ok(&lua)
}

fn eval_ok(lua: &str) -> bool {
    Command::new("hyprctl")
        .args(["eval", lua])
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "ok")
        .unwrap_or(false)
}

/// Installs the placement rule for a window about to be created. False if Hyprland did not
/// take it (the caller still corrects the position once the window shows up).
pub fn set_place_rule(title: &str, g: &Geometry) -> bool {
    if g.w <= 0 || g.h <= 0 {
        return false;
    }
    let Some(monitors) = hyprctl_json(&["monitors"]) else { return false };
    let Some(&(mx, my, _, _)) = parse_monitor_rects(&monitors).get(&g.monitor) else { return false };
    let with_workspace = g.workspace.starts_with("special:")
        || hyprctl_json(&["workspaces"]).is_some_and(|j| parse_workspace_names(&j).contains(&g.workspace));
    let Some(lua) = lua_place_rule(&place_rule_name(title), title, g, (mx, my), with_workspace) else { return false };
    eval_ok(&lua)
}

pub fn focus_window(address: &str) -> bool {
    valid_address(address) && dispatch(&lua_focus_cmd(address), &classic_focus_cmd(address))
}

pub fn hyprctl_json(args: &[&str]) -> Option<String> {
    let o = Command::new("hyprctl").arg("-j").args(args).output().ok()?;
    if !o.status.success() {
        return None;
    }
    String::from_utf8(o.stdout).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS: &str = r#"[{"id":0,"name":"eDP-1","solitaryBlockedBy":["WINDOWED","CANDIDATE"]},{"id":1,"name":"HDMI-A-1","solitaryBlockedBy":[]}]"#;

    #[test]
    fn parse_clients_extracts_geometry() {
        let clients = r#"[
          {"address":"0x55fff0a6cc10","at":[222,99],"size":[874,522],"workspace":{"id":-98,"name":"special:minimized"},"floating":true,"monitor":0,"class":"x","title":"Sec Notes · nota abc"},
          {"address":"0x1","at":[0,0],"size":[10,10],"workspace":{"id":1,"name":"1"},"monitor":1,"class":"y","title":"Other"},
          {"address":"0x2","at":[5,6],"size":[7,8],"workspace":{"id":2,"name":"2"},"monitor":1,"class":"z","title":"Sec Notes"}
        ]"#;
        let names = parse_monitor_names(MONITORS);
        assert_eq!(names.get(&1).map(String::as_str), Some("HDMI-A-1"));
        let r = parse_clients(clients, &names, NOTE_TITLE_PREFIX);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].0, "Sec Notes · nota abc");
        assert_eq!(r[0].1, "0x55fff0a6cc10");
        assert_eq!(
            r[0].2,
            Geometry { workspace: "special:minimized".into(), monitor: "eDP-1".into(), x: 222, y: 99, w: 874, h: 522 }
        );
        assert!(parse_clients("garbage", &names, NOTE_TITLE_PREFIX).is_empty());
    }

    #[test]
    fn monitor_rects_are_layout_sized() {
        let j = r#"[
          {"id":0,"name":"eDP-1","x":0,"y":0,"width":2560,"height":1600,"scale":1.6},
          {"id":1,"name":"HDMI-A-1","x":2560,"y":-120,"width":1920,"height":1080,"scale":1.0},
          {"id":2,"name":"bad","x":0,"y":0,"width":10,"height":10},
          {"id":3,"name":"rot","x":0,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":1}
        ]"#;
        let r = parse_monitor_rects(j);
        assert_eq!(r.get("eDP-1"), Some(&(0, 0, 1600, 1000)));
        assert_eq!(r.get("HDMI-A-1"), Some(&(2560, -120, 1920, 1080)));
        assert_eq!(r.get("bad"), Some(&(0, 0, 10, 10)), "missing scale counts as 1");
        assert_eq!(r.get("rot"), Some(&(0, 0, 1080, 1920)), "odd transform swaps w and h");
        assert!(parse_monitor_rects("nope").is_empty());
    }

    #[test]
    fn parse_locked_cases() {
        assert_eq!(parse_locked(r#"[{"solitaryBlockedBy":["LOCK"]},{"solitaryBlockedBy":["WORKSPACE"]}]"#), Some(true));
        assert_eq!(parse_locked(MONITORS), Some(false));
        assert_eq!(parse_locked(r#"[{"id":0}]"#), Some(false));
        assert_eq!(parse_locked(r#"[{"solitaryBlockedBy":["WORKSPACE"]}]"#), None);
        assert_eq!(parse_locked("[]"), None);
        assert_eq!(parse_locked("nope"), None);
    }

    #[test]
    fn dispatch_command_strings() {
        let a = "0x55ff";
        assert_eq!(
            lua_workspace_cmd(a, "3"),
            r#"hl.dsp.window.move({ window = "address:0x55ff", workspace = "3", follow = false })"#
        );
        assert_eq!(lua_move_cmd(a, 10, -20), r#"hl.dsp.window.move({ window = "address:0x55ff", x = 10, y = -20 })"#);
        assert_eq!(lua_resize_cmd(a, 300, 200), r#"hl.dsp.window.resize({ window = "address:0x55ff", x = 300, y = 200 })"#);
        assert_eq!(lua_focus_cmd(a), r#"hl.dsp.focus({ window = "address:0x55ff" })"#);
        assert_eq!(classic_workspace_cmd(a, "special:minimized"), "movetoworkspacesilent special:minimized,address:0x55ff");
        assert_eq!(classic_move_cmd(a, 10, -20), "movewindowpixel exact 10 -20,address:0x55ff");
        assert_eq!(classic_resize_cmd(a, 300, 200), "resizewindowpixel exact 300 200,address:0x55ff");
        assert_eq!(classic_focus_cmd(a), "focuswindow address:0x55ff");
    }

    #[test]
    fn workspace_names_and_monitor_cmd() {
        let n = parse_workspace_names(r#"[{"id":1,"name":"1"},{"id":-98,"name":"special:minimized"}]"#);
        assert!(n.contains("1") && n.contains("special:minimized") && n.len() == 2);
        assert!(parse_workspace_names("x").is_empty());
        assert_eq!(classic_ws_to_monitor_cmd("3", "eDP-1"), "moveworkspacetomonitor 3 eDP-1");
        assert!(valid_monitor("eDP-1"));
        for bad in ["", "a b", "a,b", "a\"b", "a\\b", "a\nb"] {
            assert!(!valid_monitor(bad), "{bad:?}");
        }
    }

    #[test]
    fn validation_rejects_bad_input() {
        assert!(valid_address("0x55fff0a6cc10"));
        for bad in ["", "0x", "55ff", "0xZZ", "0x1\" ", "0X1A", "0x1;rm"] {
            assert!(!valid_address(bad), "{bad}");
        }
        assert!(valid_workspace("special:minimized"));
        assert!(valid_workspace("3"));
        for bad in ["", "a\"b", "a\\b", "a\nb", "a,b"] {
            assert!(!valid_workspace(bad), "{bad:?}");
        }
    }

    #[test]
    fn place_rule_lua_is_relative_to_the_monitor_and_escaped() {
        let g = Geometry { workspace: "3".into(), monitor: "eDP-1".into(), x: 1400, y: 50, w: 300, h: 200 };
        let lua = lua_place_rule("n", "Sec Notes · nota a.b", &g, (1366, 0), true).unwrap();
        assert_eq!(
            lua,
            r#"hl.window_rule({ name = "n", match = { class = "^(sec-notes)$", title = "^Sec Notes · nota a\\.b$" }, float = true, size = "300 200", move = "34 50", workspace = "3 silent" })"#
        );
        let sem_ws = lua_place_rule("n", "t", &g, (0, 0), false).unwrap();
        assert!(!sem_ws.contains("workspace"));
        assert!(lua_place_rule("n", "a\"b", &g, (0, 0), true).is_none());
        let ruim = Geometry { workspace: "a\"b".into(), ..g };
        assert!(lua_place_rule("n", "t", &ruim, (0, 0), true).is_none());
    }

    #[test]
    fn clear_place_rule_keeps_the_name_and_drops_the_place() {
        let lua = lua_clear_place_rule("n", "Sec Notes · nota x").unwrap();
        assert_eq!(
            lua,
            r#"hl.window_rule({ name = "n", match = { class = "^(sec-notes)$", title = "^Sec Notes · nota x$" }, float = true })"#
        );
        assert!(lua_clear_place_rule("n", "a\\b").is_none());
        assert_eq!(place_rule_name("t"), place_rule_name("t"));
        assert_ne!(place_rule_name("t"), place_rule_name("u"));
    }
}

/// Hyprland exposes pin as a toggle. Read the current state before dispatching.
pub fn set_pinned(title: &str, desired: bool) -> Result<(), String> {
    let clients = hyprctl_json(&["clients"]).ok_or("Hyprland indisponível")?;
    let data: Vec<Value> = serde_json::from_str(&clients).map_err(|_| "Resposta inválida do Hyprland")?;
    let mut matches = data.iter().filter(|c| c["title"].as_str() == Some(title)
        && c["pid"].as_u64() == Some(u64::from(std::process::id())));
    let c = matches.next().ok_or("Nota não encontrada no Hyprland")?;
    if matches.next().is_some() { return Err("Janela ambígua".into()); }
    let address = c["address"].as_str().filter(|s| valid_address(s)).ok_or("Janela inválida")?;
    let current = c["pinned"].as_bool().ok_or("Fixação indisponível")?;
    if current == desired { return Ok(()); }
    if !dispatch(&format!(r#"hl.dsp.window.pin({{ window = "address:{address}" }})"#),
                 &format!("pin address:{address}")) {
        return Err("Não foi possível alterar a fixação no Hyprland.".into());
    }
    Ok(())
}
