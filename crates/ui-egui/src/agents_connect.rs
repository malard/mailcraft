// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! File › Options › General › Let agents connect (#2095): the control channel started by a
//! remembered choice instead of `--control`. The host reads the choice at start, and tells the
//! window what came of it.

use egui::Ui;
use serde_json::{Value, json};

use crate::MailApp;
use crate::theme::Tokens;

/// The port used until the owner names another.
pub const PORT: u16 = 45257;
/// The lowest port that can be named: those below belong to the system.
const LOWEST: u16 = 1024;

/// What became of the control channel at start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    /// Not asked for.
    #[default]
    Off,
    Open(u16),
    /// Asked for, but nobody can connect: the port couldn't be had, or the key not written.
    Failed(u16),
}

/// The port in `ui.json`; anything that isn't one is the usual port, and the rest of the file
/// still counts.
pub(crate) fn read_port<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let value = <Value as serde::Deserialize>::deserialize(d)?;
    Ok(port_in(&value).unwrap_or(PORT))
}

fn port_in(value: &Value) -> Option<u16> {
    value.as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n >= LOWEST)
}

/// `ui.agentsConnect`: only ever the owner's own (`agent::access` says never), since an agent
/// can't be the one to open its own way in, or to move it.
pub(crate) fn set(app: &mut MailApp, p: &Value) -> Result<Value, String> {
    let port = match p.get("port") {
        None => app.ui.agents_port,
        Some(v) => port_in(v).ok_or("port must be a number from 1024 to 65535")?,
    };
    let on = match p.get("value") {
        None if p.get("port").is_some() => app.ui.agents_connect,
        None => !app.ui.agents_connect,
        Some(Value::Bool(on)) => *on,
        Some(_) => return Err("value must be a boolean".into()),
    };
    app.ui.agents_connect = on;
    app.ui.agents_port = port;
    Ok(json!({"value": on, "port": port}))
}

/// Whether agents can connect now, in words, and whether something is wrong; `None` when the
/// option is off and so is the channel.
fn state(app: &MailApp) -> Option<(String, bool)> {
    let wanted = app.ui.agents_connect.then_some(app.ui.agents_port);
    let tried = match app.control_channel {
        Channel::Off => None,
        Channel::Open(port) | Channel::Failed(port) => Some(port),
    };
    // Asked for on the command line, or by its variable, the channel isn't the option's.
    if wanted != tried && !(app.control_by_start && tried.is_some()) {
        return Some((tl!("Takes effect the next time MailCraft starts").to_string(), false));
    }
    let said = |text: &str, port: u16| crate::i18n::fmt(text, &[("port", &port.to_string())]);
    match app.control_channel {
        Channel::Off => None,
        Channel::Open(port) => Some((said(tl!("Agents can connect on port {port}"), port), false)),
        Channel::Failed(port) => {
            Some((said(tl!("Agents can't connect: port {port} couldn't be opened. Another program may be using it."), port), true))
        }
    }
}

/// The check box, the port beside it while it is on, and whether agents can connect.
pub(crate) fn option(app: &mut MailApp, ui: &mut Ui, t: &Tokens) {
    crate::rtl::line(ui, |ui| {
        let mut on = app.ui.agents_connect;
        let switch = ui.checkbox(&mut on, tl!("Let agents connect")).on_hover_text(tl!(
            "Agents on this computer can use MailCraft while it runs. They can read your mail, and MailCraft asks you before one sends, deletes or changes settings."
        ));
        app.hit.add("optionAgentsConnect", 0, switch.rect);
        if switch.changed() {
            let _ = app.run("ui.agentsConnect", json!({"value": on}));
        }
        if app.ui.agents_connect {
            let mut port = app.ui.agents_port;
            ui.add_space(12.0);
            let label = ui.label(tl!("Port"));
            let field = ui.add(egui::DragValue::new(&mut port).range(LOWEST..=u16::MAX).speed(0.0).update_while_editing(false)).labelled_by(label.id);
            app.hit.add("optionAgentsPort", 0, field.rect);
            if port != app.ui.agents_port {
                let _ = app.run("ui.agentsConnect", json!({"port": port}));
            }
        }
    });
    if let Some((said, wrong)) = state(app) {
        crate::rtl::line(ui, |ui| {
            // (Under the words of the check box.)
            ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
            ui.add(egui::Label::new(egui::RichText::new(said).small().color(if wrong { t.red } else { t.text_dim })).wrap());
        });
    }
}

#[cfg(test)]
#[path = "agents_connect_tests.rs"]
mod tests;
