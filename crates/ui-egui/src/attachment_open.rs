// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Attachments opened with the computer's own program for that kind of file, from a received
//! message (#126) or from the message being written.
//!
//! What the sender chose is never trusted: the kind of file decides first
//! ([`mailcraft_engine::opening::verdict`]): programs, scripts, shortcuts, installers, disk
//! images and files of no kind are not opened (the owner can save them); Office files with macros
//! and web pages are asked about first ([`question`]). The host writes the file into a folder of
//! MailCraft's own, under a name made safe, and asks the system to open it
//! ([`Services::open_file`](crate::Services::open_file)). The browser has no such thing: there the
//! file is downloaded instead. Agents can't ask for any of it (`agent::access`).
//!
//! An attached message (`message/rfc822`) is never handed to the system, whatever its name says:
//! it opens in MailCraft's own read-only window for a message file
//! ([`crate::opened_message`], #3112), held in memory, as Outlook opens one in a window of its own.

use mailcraft_engine::opening::{self, Verdict};
use mailcraft_model::{Attachment, Id};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::MailApp;

pub(crate) const OPEN: &str = "mail.openAttachment";
pub(crate) const OPEN_DRAFT: &str = "ui.openDraftAttachment";

/// The attachment the params name, with its message and its index.
fn target<'a>(app: &'a MailApp, p: &Value) -> Result<(Id, usize, &'a Attachment), String> {
    // Read as the engine reads it (#553): named wrongly, it is refused, never taken for the selection.
    let id = mailcraft_engine::p::message_strict(p)
        .map_err(|e| e.to_string())?
        .or(app.session.reading())
        .ok_or_else(|| tl!("Select a message first").to_string())?;
    let index = p.get("index").and_then(Value::as_u64).ok_or_else(|| "bad parameters: `index` (number) is required".to_string())?;
    let index = usize::try_from(index).map_err(|_| tl!("The message has no such attachment").to_string())?;
    let m = app.session.mailbox.message(id).ok_or_else(|| tl!("The message isn't there any more").to_string())?;
    let a = m.attachments.get(index).ok_or_else(|| tl!("The message has no such attachment").to_string())?;
    Ok((id, index, a))
}

/// What the owner is asked before an Office file with macros, a web page, Markdown, or a key,
/// certificate or signature is opened; `None`
/// for everything else (it opens, or it is refused, without a question).
pub(crate) fn question(app: &MailApp, p: &Value) -> Option<(String, String, String)> {
    let (_, _, a) = target(app, p).ok()?;
    // An attached message opens in MailCraft, which runs nothing of it: nothing to ask.
    if a.is_message() {
        return None;
    }
    warning(&a.name)
}

pub(crate) fn warning(name: &str) -> Option<(String, String, String)> {
    let shown = opening::file_name(name);
    let why = match opening::verdict(name) {
        Verdict::Macros => tl!("Files like this can carry macros, which run as programs do. Open it only if you know who sent it and expect it."),
        Verdict::Scripts => {
            tl!("Pages like this open in the browser, where scripts in them run. Open it only if you know who sent it and expect it.")
        }
        Verdict::Active => tl!(
            "Programs that open files like this act on what is in them: they can show web content in it, or take in the keys and certificates it holds. Open it only if you know who sent it and expect it."
        ),
        Verdict::Open | Verdict::Blocked => return None,
    };
    let text = crate::i18n::fmt(tl!("Open {name}? {why}"), &[("name", &shown), ("why", why)]);
    Some((tl!("Opening Mail Attachment").to_string(), text, tl!("Open").to_string()))
}

fn draft_target<'a>(app: &'a MailApp, p: &Value) -> Result<&'a Attachment, String> {
    let id = mailcraft_engine::p::id_strict(p, "compose")
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "bad parameters: `compose` (number) is required".to_string())?;
    let index = p.get("index").and_then(Value::as_u64).ok_or_else(|| "bad parameters: `index` (number) is required".to_string())?;
    let draft = app.session.composing_by_id(id).ok_or_else(|| tl!("The draft isn't open any more").to_string())?;
    let index = usize::try_from(index).ok();
    index.and_then(|index| draft.attachments.get(index)).ok_or_else(|| tl!("The message has no such attachment").to_string())
}

/// Bind the question to the name and bytes it asked about, even if the draft is edited while
/// the question is open. A stored attachment already has the digest of its bytes.
fn draft_attachment_identity(attachment: &Attachment) -> Value {
    let digest = match attachment.kept.filter(|_| attachment.data.is_empty()) {
        Some(reference) => reference.sha256,
        None => Sha256::digest(attachment.data.as_slice()).into(),
    };
    json!([attachment.name, digest])
}

pub(crate) fn draft_question(app: &MailApp, p: &Value) -> Option<crate::dialogs::Question> {
    let attachment = draft_target(app, p).ok()?;
    let (title, text, action) = warning(&attachment.name)?;
    Some(crate::dialogs::Question::new(
        &title,
        text,
        &action,
        json!({"confirmed": true, "draftAttachmentAsked": draft_attachment_identity(attachment)}),
    ))
}

/// What the owner is told when an attachment isn't opened on Linux or a BSD because neither
/// program that says what kind of file it is (`gio`, `kmimetypefinder`) is installed: the host
/// opens a file only once the desktop has said it is the kind its name says.
pub fn no_kind_teller_text() -> String {
    tl!("To open an attachment, MailCraft first asks the desktop what kind of file it is, and neither gio (from GLib) nor kmimetypefinder (from KDE) is installed. Install one of them, or save the attachment with Save As.").to_string()
}

/// What the owner is told when an attachment of a kind whose name has several types (a `.png`
/// can be two kinds of picture) isn't opened from the Flatpak sandbox: the computer outside types
/// it again, and may tell them apart by what is in the file.
pub fn sandbox_kind_text() -> String {
    tl!("This copy of MailCraft runs in a Flatpak sandbox, where it can't make sure that a file of this kind opens with the right program. Save it with Save As and open it yourself.").to_string()
}

/// `mail.openAttachment` from the window, the control channel or a test.
pub(crate) fn ui_command(app: &mut MailApp, id: &str, p: &Value) -> Option<Result<Value, String>> {
    match id {
        OPEN => Some(open(app, p)),
        OPEN_DRAFT => Some(open_draft(app, p)),
        _ => None,
    }
}

fn open(app: &mut MailApp, p: &Value) -> Result<Value, String> {
    let (message, index, a) = target(app, p)?;
    if a.is_message() {
        let size = a.size();
        // (One kept from before #3112 goes by its subject, as it is shown.)
        let shown =
            app.session.mailbox.message(message).and_then(|m| app.session.attachment_names(m).get(index).cloned()).unwrap_or_else(|| a.name.clone());
        return open_message(app, message, index, opening::file_name(&shown), size);
    }
    let name = a.name.clone();
    let file = checked_file(&name, p, false)?;
    let bytes = app.session.read_attachment(message, index).map_err(|e| e.to_string())?;
    handoff(app, file, &bytes, false)
}

/// An attached message, in a window of MailCraft's own for a message file (#3112): read from the
/// mailbox into memory, parsed as a message file the system handed over is, and never written
/// anywhere. Answers `{"name", "window"}`.
fn open_message(app: &mut MailApp, message: Id, index: usize, name: String, size: usize) -> Result<Value, String> {
    let too_large = || {
        crate::i18n::fmt(
            tl!("{name} is larger than {mb} MB: save it with Save As and bring it in with File › Import"),
            &[("name", &name), ("mb", &(crate::opened_message::MAX_BYTES >> 20).to_string())],
        )
    };
    if u64::try_from(size).map_or(true, |n| n > crate::opened_message::MAX_BYTES) {
        return Err(too_large());
    }
    let bytes = app.session.read_attachment(message, index).map_err(|e| e.to_string())?;
    if u64::try_from(bytes.len()).map_or(true, |n| n > crate::opened_message::MAX_BYTES) {
        return Err(too_large());
    }
    // (Read as a message file whatever the sender named it: its kind says what it is.)
    let read = mailcraft_engine::io::parse_unfiled("message.eml", &bytes)
        .map_err(|_| crate::i18n::fmt(tl!("{name} can't be read as a message: save it with Save As"), &[("name", &name)]))?;
    let window = app.windows.add_file(std::sync::Arc::new(read), bytes)?;
    Ok(json!({"name": name, "window": window}))
}

fn open_draft(app: &mut MailApp, p: &Value) -> Result<Value, String> {
    let attachment = draft_target(app, p)?;
    let file = checked_file(&attachment.name, p, true)?;
    if p.get("draftAttachmentAsked").is_some_and(|asked| *asked != draft_attachment_identity(attachment)) {
        return Err(tl!("Nothing was done: what you were asked about has changed since. Ask again.").into());
    }
    let read = app.session.attachment_reader(attachment).map_err(|e| e.to_string())?;
    let bytes = read().map_err(|e| e.to_string())?;
    handoff(app, file, &bytes, true)
}

pub(crate) fn checked_file(name: &str, p: &Value, draft: bool) -> Result<String, String> {
    let verdict = opening::verdict(name);
    if verdict == Verdict::Blocked {
        return Err(if draft {
            let shown: String = opening::file_name(name).chars().take(60).collect();
            crate::i18n::fmt(tl!("MailCraft can't open {name} because of its file type."), &[("name", &shown)])
        } else {
            opening::blocked_message(name)
        });
    }
    // The window asks first ([`question`]) and its yes says so; any other caller says so itself.
    if verdict.asks() && p.get("confirmed").and_then(Value::as_bool) != Some(true) {
        return Err("bad parameters: this kind of file is asked about first; `\"confirmed\": true` says the owner said yes".into());
    }
    Ok(opening::file_name(name))
}

pub(crate) fn handoff(app: &mut MailApp, file: String, bytes: &[u8], draft: bool) -> Result<Value, String> {
    if let Some(open_file) = &app.services.open_file {
        open_file(&file, bytes)?;
        app.status(crate::i18n::fmt(tl!("Opening {name}"), &[("name", &file)]));
        return Ok(json!({"name": file, "opened": true}));
    }
    // The browser opens nothing of the computer's: the file is downloaded instead.
    if let Some(download) = &app.services.download {
        download(&file, bytes)?;
        app.status(crate::i18n::fmt(tl!("Downloaded {name}"), &[("name", &file)]));
        return Ok(json!({"name": file, "downloaded": true}));
    }
    Err(if draft { tl!("Attachments can't be opened here.") } else { tl!("Attachments can't be opened here: save it with Save As instead.") }.into())
}

#[cfg(test)]
mod tests;
