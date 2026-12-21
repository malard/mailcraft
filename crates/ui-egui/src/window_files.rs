// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The files of a message shown in a window of a message file (#515: an `.eml` the system
//! opened; #3112: an attached message opened from a message): they are in the window's memory,
//! and open and save from there as a message's files do from the reading pane. Nothing is added
//! to the mailbox.
//!
//! Opening goes by the same rules ([`crate::attachment_open`]): what a file's kind says decides,
//! programs and the like are refused, Office files with macros, web pages and the like are asked
//! about first, and the file is written under a name made safe and handed to the computer's own
//! program for it. An attached message among them opens in another such window, at most
//! [`MAX_DEPTH`] deep and with at most [`MAX_HELD`] bytes held by them all. Save As and Save All
//! Attachments write the files' bytes, each under its safe name, never over another file.
//! Agents can ask for none of it (`agent::access`).

use std::sync::Arc;

use egui::Ui;
use mailcraft_engine::opening;
use mailcraft_model::{Attachment, Message};
use serde_json::{Value, json};

use crate::MailApp;
use crate::files::{AfterPick, FileDialogRequest};

pub(crate) const OPEN: &str = "ui.openWindowAttachment";
pub(crate) const SAVE: &str = "ui.saveWindowAttachment";
pub(crate) const SAVE_ALL: &str = "ui.saveAllWindowAttachments";

/// How many attached messages deep windows of message files go: one opened from a window this
/// deep is refused.
pub const MAX_DEPTH: usize = 8;

/// The most bytes the windows of message files hold in all: an attached message that would take
/// them past it is refused.
pub const MAX_HELD: u64 = if cfg!(test) { 1 << 20 } else { 256 << 20 };

/// The window `p` names (`window`) and the file of its message `p` names (`index`).
fn target(app: &MailApp, p: &Value) -> Result<(u64, Arc<Message>, usize, usize), String> {
    let window = p.get("window").and_then(Value::as_u64).ok_or_else(|| "bad parameters: `window` (number) is required".to_string())?;
    let (message, depth) = app.windows.file(window).ok_or_else(|| tl!("No window shows a message file").to_string())?;
    let index = p.get("index").and_then(Value::as_u64).ok_or_else(|| "bad parameters: `index` (number) is required".to_string())?;
    let index = usize::try_from(index)
        .ok()
        .filter(|i| *i < message.attachments.len())
        .ok_or_else(|| tl!("The message has no such attachment").to_string())?;
    Ok((window, message, index, depth))
}

fn attachment(message: &Message, index: usize) -> Result<&Attachment, String> {
    message.attachments.get(index).ok_or_else(|| tl!("The message has no such attachment").to_string())
}

/// What the owner is asked before a file of a kind that asks first is opened from a window of a
/// message file; `None` for everything else.
pub(crate) fn question(app: &MailApp, p: &Value) -> Option<(String, String, String)> {
    let (_, message, index, _) = target(app, p).ok()?;
    let a = attachment(&message, index).ok()?;
    if a.is_message() {
        return None;
    }
    crate::attachment_open::warning(&a.name)
}

/// The commands of this module, from the window, the control channel or a test.
pub(crate) fn ui_command(app: &mut MailApp, id: &str, p: &Value) -> Option<Result<Value, String>> {
    match id {
        OPEN => Some(open(app, p)),
        SAVE => Some(save(app, p)),
        SAVE_ALL => Some(save_all(app, p)),
        _ => None,
    }
}

fn open(app: &mut MailApp, p: &Value) -> Result<Value, String> {
    let (_, message, index, depth) = target(app, p)?;
    let a = attachment(&message, index)?;
    if a.is_message() {
        return open_message(app, a, depth);
    }
    let file = crate::attachment_open::checked_file(&a.name, p, false)?;
    crate::attachment_open::handoff(app, file, &a.data, false)
}

/// An attached message inside one shown in a window of a message file: in another such window,
/// one deeper, within [`MAX_DEPTH`] and [`MAX_HELD`].
fn open_message(app: &mut MailApp, a: &Attachment, depth: usize) -> Result<Value, String> {
    let name = opening::file_name(&a.name);
    if depth.saturating_add(1) >= MAX_DEPTH {
        return Err(crate::i18n::fmt(tl!("{name} is nested too deep to open here: save it with Save As"), &[("name", &name)]));
    }
    let size = u64::try_from(a.data.len()).unwrap_or(u64::MAX);
    if size > crate::opened_message::MAX_BYTES || app.windows.file_bytes().saturating_add(size) > MAX_HELD {
        return Err(crate::i18n::fmt(
            tl!("{name} is too large to open while these windows are open: close one, or save it with Save As"),
            &[("name", &name)],
        ));
    }
    let read = mailcraft_engine::io::parse_unfiled("message.eml", &a.data)
        .map_err(|_| crate::i18n::fmt(tl!("{name} can't be read as a message: save it with Save As"), &[("name", &name)]))?;
    let window = app.windows.add_file_at(Arc::new(read), a.data.clone(), depth.saturating_add(1))?;
    Ok(json!({"name": name, "window": window}))
}

/// Save As: the file to `path`; without one, where the owner says (a download in the browser),
/// or its bytes answered as `data` where nothing can ask.
fn save(app: &mut MailApp, p: &Value) -> Result<Value, String> {
    let (window, message, index, _) = target(app, p)?;
    let a = attachment(&message, index)?;
    let name = opening::save_name(&a.name);
    match p.get("path").and_then(Value::as_str) {
        #[cfg(not(target_arch = "wasm32"))]
        Some(path) => {
            // A sender's bytes: marked as a browser marks a download.
            mailcraft_engine::mark::write_from_mail(std::path::Path::new(path), &a.data).map_err(|e| format!("{path}: {e}"))?;
            Ok(json!({"name": name, "path": path, "bytes": a.data.len()}))
        }
        _ => {
            if let Some(download) = &app.services.download {
                download(&name, &a.data)?;
                app.status(crate::i18n::fmt(tl!("Downloaded {name}"), &[("name", &name)]));
                return Ok(json!({"name": name, "downloaded": true}));
            }
            if app.services.file_dialog.is_some() {
                let after = AfterPick::Export { command: SAVE.to_string(), params: json!({"window": window, "index": index}) };
                return crate::files::ask(app, FileDialogRequest::Save { name }, after);
            }
            Ok(json!({"name": name, "bytes": a.data.len(), "data": mailcraft_engine::cmd::base64_encode(&a.data)}))
        }
    }
}

/// Save All Attachments: every file the message lists into the folder `path`, each under its
/// safe name, numbered past a file of that name already there; without one, into a folder the
/// owner picks (each downloaded in the browser), or their bytes answered as `data`.
fn save_all(app: &mut MailApp, p: &Value) -> Result<Value, String> {
    let window = p.get("window").and_then(Value::as_u64).ok_or_else(|| "bad parameters: `window` (number) is required".to_string())?;
    let (message, _) = app.windows.file(window).ok_or_else(|| tl!("No window shows a message file").to_string())?;
    let listed: Vec<(String, &Attachment)> = message.listed_attachments().map(|(_, a)| (opening::save_name(&a.name), a)).collect();
    if listed.is_empty() {
        return Err(tl!("The message has no attachments to save").to_string());
    }
    match p.get("path").and_then(Value::as_str) {
        #[cfg(not(target_arch = "wasm32"))]
        Some(folder) => into_folder(&listed, folder),
        _ => {
            if let Some(download) = &app.services.download {
                for (name, a) in &listed {
                    download(name, &a.data)?;
                }
                app.status(tln!(listed.len(), "Downloaded {n} attachment", "Downloaded {n} attachments"));
                return Ok(json!({"saved": listed.len(), "downloaded": true}));
            }
            if app.services.file_dialog.is_some() {
                return crate::files::ask(
                    app,
                    FileDialogRequest::Folder,
                    AfterPick::Export { command: SAVE_ALL.to_string(), params: json!({"window": window}) },
                );
            }
            let files: Vec<Value> = listed
                .iter()
                .map(|(name, a)| json!({"name": name, "bytes": a.data.len(), "data": mailcraft_engine::cmd::base64_encode(&a.data)}))
                .collect();
            Ok(json!({"saved": files.len(), "files": files}))
        }
    }
}

/// Each file written into `folder`, which must be there already, under a name nothing there has.
#[cfg(not(target_arch = "wasm32"))]
fn into_folder(listed: &[(String, &Attachment)], folder: &str) -> Result<Value, String> {
    /// Most numbered names tried for one file.
    const MAX_TRIES: u32 = 1000;
    let dir = std::path::Path::new(folder);
    if !dir.is_dir() {
        return Err(format!("{folder}: not a folder"));
    }
    let mut files = Vec::new();
    for (name, a) in listed {
        let mut written = None;
        for n in 1..=MAX_TRIES {
            let candidate = mailcraft_engine::cmd::mail::save_all::numbered(name, n);
            let path = dir.join(&candidate);
            // Only where nothing is: never over another file, nor through a link.
            match mailcraft_engine::mark::write_new_from_mail(&path, &a.data) {
                Ok(()) => {
                    written = Some((candidate, path));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
        let (saved, path) = written
            .ok_or_else(|| crate::i18n::fmt(tl!("{name} couldn't be saved: the folder has too many files of that name"), &[("name", name)]))?;
        files.push(json!({"name": saved, "path": path.to_string_lossy(), "bytes": a.data.len()}));
    }
    Ok(json!({"saved": files.len(), "path": folder, "files": files}))
}

/// A file's menu in a window of a message file, from a right-click on its chip and from the
/// chip's `▾`: Open, Save As, Save All Attachments.
/// (Run once the windows are laid out: the window is out of the open ones while it is.)
pub(crate) fn menu(ui: &mut Ui, app: &mut MailApp, window: u64, index: usize) {
    let file = json!({"window": window, "index": index});
    for (label, id, params) in
        [(tl!("Open"), OPEN, file.clone()), (tl!("Save As…"), SAVE, file), (tl!("Save All Attachments…"), SAVE_ALL, json!({"window": window}))]
    {
        if ui.add(egui::Button::new(label).min_size(egui::vec2(190.0, 0.0))).clicked() {
            app.windows.run_after(id, params);
            ui.close();
        }
    }
}

#[cfg(test)]
#[path = "window_files_tests.rs"]
mod window_files_tests;
