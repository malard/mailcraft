// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! File › Options › General › Let agents connect: off until the owner turns it on, kept with the
//! window's settings, never an agent's to change, and honest about whether anybody can connect.

use egui_kittest::kittest::Queryable as _;
use mailcraft_engine::agent;
use serde_json::json;

use super::*;
use crate::UiState;
use crate::people_view::testing;

fn window(set: impl Fn(&mut MailApp)) -> egui_kittest::Harness<'static, MailApp> {
    let mut w = testing::window("view.mail");
    // (The sample's reminders would lie over the options.)
    w.run_steps(3);
    w.state_mut().execute("ui.snoozeReminders", json!({"minutes": 10080})).unwrap();
    set(w.state_mut());
    w.state_mut().execute("ui.backstage", json!({"value": true, "page": "options"})).unwrap();
    w.run_steps(4);
    w
}

#[test]
fn it_is_off_for_old_settings_and_damaged_ones_lose_nothing_else() {
    let old: UiState = serde_json::from_value(json!({"theme": "dark"})).unwrap();
    assert!(!old.agents_connect);
    assert_eq!(old.agents_port, PORT);
    let saved = serde_json::to_value(UiState { agents_connect: true, agents_port: 7991, ..old }).unwrap();
    let back: UiState = serde_json::from_value(saved).unwrap();
    assert!(back.agents_connect);
    assert_eq!(back.agents_port, 7991);
    for junk in [json!("7991"), json!(80), json!(70000), json!(-1), json!(null), json!([])] {
        let damaged: UiState = serde_json::from_value(json!({"agentsConnect": junk, "agentsPort": junk, "theme": "dark"})).unwrap();
        assert!(!damaged.agents_connect, "{junk}");
        assert_eq!(damaged.agents_port, PORT, "{junk}");
        assert_eq!(damaged.theme, crate::theme::Appearance::Dark);
    }
}

#[test]
fn the_command_takes_a_choice_and_a_port_and_refuses_what_is_neither() {
    let mut w = testing::window("view.mail");
    let app = w.state_mut();
    assert_eq!(app.execute("ui.agentsConnect", json!({})).unwrap(), json!({"value": true, "port": PORT}));
    assert_eq!(
        app.execute("ui.agentsConnect", json!({"port": 7991})).unwrap(),
        json!({"value": true, "port": 7991}),
        "a port alone turns nothing off"
    );
    for bad in [json!({"port": 80}), json!({"port": 65536}), json!({"port": "7991"}), json!({"value": 1}), json!({"value": false, "port": 1})] {
        assert!(app.execute("ui.agentsConnect", bad.clone()).is_err(), "{bad}");
        assert!(app.ui.agents_connect && app.ui.agents_port == 7991, "{bad} changed something");
    }
    assert_eq!(app.execute("ui.agentsConnect", json!({"value": false})).unwrap()["value"], false);
}

#[test]
fn an_agent_never_opens_its_own_way_in() {
    assert_eq!(agent::access("ui.agentsConnect"), Some(agent::Access::Never));
}

#[test]
fn the_line_says_whether_agents_can_connect() {
    let says = |on: bool, port: u16, channel: Channel, by_start: bool| {
        let mut w = testing::window("view.mail");
        let app = w.state_mut();
        (app.ui.agents_connect, app.ui.agents_port, app.control_channel, app.control_by_start) = (on, port, channel, by_start);
        state(app)
    };
    let next = Some(("Takes effect the next time MailCraft starts".to_string(), false));
    let open = |p: u16| Some((format!("Agents can connect on port {p}"), false));
    assert_eq!(says(false, PORT, Channel::Off, false), None);
    assert_eq!(says(true, PORT, Channel::Off, false), next, "just turned on");
    assert_eq!(says(true, PORT, Channel::Open(PORT), false), open(PORT));
    assert_eq!(says(true, 7991, Channel::Open(PORT), false), next, "moved to another port");
    assert_eq!(says(false, PORT, Channel::Open(PORT), false), next, "just turned off, and still open");
    assert_eq!(says(false, PORT, Channel::Open(7991), true), open(7991), "opened by --control, whatever the option says");
    let failed = says(true, PORT, Channel::Failed(PORT), false).unwrap();
    assert!(failed.1 && failed.0.starts_with("Agents can't connect: port 45257"), "{failed:?}");
}

#[test]
fn the_box_is_ticked_by_a_click_and_the_port_shows_with_it() {
    let mut w = window(|_| {});
    assert!(w.state().hit.rect("optionAgentsPort", 0).is_none(), "no port while it is off");
    w.get_by_label("Let agents connect").click();
    w.run_steps(4);
    assert!(w.state().ui.agents_connect);
    assert!(w.state().hit.rect("optionAgentsPort", 0).is_some());
    assert!(w.query_by_label("Takes effect the next time MailCraft starts").is_some());
}
