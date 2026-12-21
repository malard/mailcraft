// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! An attached message (`message/rfc822`) opens in MailCraft's own window for a message file
//! (#3112), held in memory, from a double click, its menu's Open and `mail.openAttachment`: never
//! through the system's program for `.eml` files.

use std::sync::{Arc, Mutex};

use egui::PointerButton;
use egui_kittest::kittest::{NodeT, Queryable};
use mailcraft_model::Attachment;
use serde_json::{Value, json};

use crate::people_view::testing::{self, Window, click};
use crate::reading::attachment_key;

/// A message of the sample mailbox that carries files.
const A: u64 = 13;

type Opened = Arc<Mutex<Vec<String>>>;

/// An attached message whose subject is `subject`, with a file of its own.
fn inner(subject: &str) -> Vec<u8> {
    format!(
        "From: Kit <kit@example.org>\r\nTo: Ada <ada@example.org>\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"in\"\r\n\r\n--in\r\nContent-Type: text/plain\r\n\r\nThe figures are attached.\r\n\
         --in\r\nContent-Type: application/pdf; name=\"figures.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--in--\r\n"
    )
    .into_bytes()
}

/// The sample mailbox with message `A` in the reading pane carrying `files`, and a host that
/// notes what it is asked to open with another program.
fn window_with(files: Vec<Attachment>) -> (Window, Opened) {
    let mut h = testing::window("view.mail");
    let app = h.state_mut();
    let _ = app.execute("ui.dismissReminder", json!({"all": true}));
    app.session.mailbox.message_mut(A).unwrap().attachments = files;
    let opened: Opened = Default::default();
    let sink = opened.clone();
    app.services.open_file = Some(Box::new(move |name, _| {
        sink.lock().unwrap().push(name.to_string());
        Ok(())
    }));
    app.run("mail.select", json!({"id": A})).unwrap();
    h.run_steps(5);
    (h, opened)
}

fn two_attached() -> Vec<Attachment> {
    vec![
        Attachment::new("Quarterly figures.eml", "message/rfc822", inner("Quarterly figures")),
        Attachment::new("Re_ Plans.eml", "message/rfc822", inner("Re: Plans")),
    ]
}

fn file_windows(h: &Window) -> Vec<Value> {
    crate::windows::inspect(h.state()).as_array().unwrap().iter().filter(|w| w["kind"] == "file").cloned().collect()
}

fn chip(h: &Window, index: usize) -> egui::Pos2 {
    h.state().hit.rect_in(0, "attachment", attachment_key(A, index)).unwrap_or_else(|| panic!("no chip {index}")).center()
}

#[test]
fn a_double_click_opens_it_in_a_window_of_mailcraft_s_own() {
    let (mut h, opened) = window_with(two_attached());
    let before = h.state().session.mailbox.messages.len();
    let at = chip(&h, 1);
    click(&mut h, at, PointerButton::Primary, 2);
    h.run_steps(5);
    let windows = file_windows(&h);
    assert_eq!(windows.len(), 1, "{windows:?}");
    assert_eq!(windows[0]["title"], "Re: Plans", "{windows:?}");
    // Held in memory: nothing went to the system, and nothing was filed.
    assert!(opened.lock().unwrap().is_empty());
    assert_eq!(h.state().session.mailbox.messages.len(), before);
    // Its Save As writes the attached message as it came.
    let saved = h.state_mut().run("ui.saveWindowMessage", json!({"window": windows[0]["id"]})).unwrap();
    assert_eq!(saved["name"], "Re_ Plans.eml");
    assert_eq!(mailcraft_engine::cmd::base64_decode(saved["data"].as_str().unwrap()).unwrap(), inner("Re: Plans"));
    // Its own file is listed there.
    assert!(h.query_all_by_label_contains("figures.pdf").next().is_some(), "the attached message's own file");
}

#[test]
fn its_menu_and_the_command_open_it_in_the_window_too() {
    let (mut h, opened) = window_with(two_attached());
    // The menu's Open.
    let drop = h.state().hit.rect_in(0, "attachmentMenu", attachment_key(A, 0)).unwrap().center();
    click(&mut h, drop, PointerButton::Primary, 1);
    let open = h
        .query_all_by_label_contains("Open")
        .find(|n| n.accesskit_node().label().is_some_and(|l| l.trim() == "Open"))
        .map(|n| n.rect().center())
        .expect("Open");
    click(&mut h, open, PointerButton::Primary, 1);
    h.run_steps(5);
    assert_eq!(file_windows(&h).first().map(|w| w["title"].clone()), Some(json!("Quarterly figures")));
    // The command, as the control channel asks for it: it answers the window.
    let r = h.state_mut().run("mail.openAttachment", json!({"id": A, "index": 1})).unwrap();
    assert_eq!(r["name"], "Re_ Plans.eml");
    let window = r["window"].as_u64().unwrap();
    h.run_steps(3);
    assert!(file_windows(&h).iter().any(|w| w["id"] == json!(window) && w["title"] == "Re: Plans"));
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn its_kind_decides_not_its_name() {
    // Named as a program or a web page by its sender: still a message, opened by MailCraft, with
    // nothing asked first.
    let (mut h, opened) = window_with(vec![
        Attachment::new("setup.exe", "message/rfc822", inner("One")),
        Attachment::new("page.html", "Message/RFC822", inner("Two")),
        Attachment::new("no kind", "message/rfc822", inner("Three")),
    ]);
    for index in 0..3 {
        assert!(crate::attachment_open::question(h.state(), &json!({"id": A, "index": index})).is_none());
        h.state_mut().run("mail.openAttachment", json!({"id": A, "index": index})).unwrap();
    }
    h.run_steps(3);
    let titles: Vec<Value> = file_windows(&h).iter().map(|w| w["title"].clone()).collect();
    assert_eq!(titles, [json!("One"), json!("Two"), json!("Three")]);
    assert!(opened.lock().unwrap().is_empty());
    // A file named `.eml` that isn't one by its kind goes on as any other file does.
    let (mut h, opened) = window_with(vec![Attachment::new("other.eml", "application/octet-stream", inner("Four"))]);
    let _ = h.state_mut().run("mail.openAttachment", json!({"id": A, "index": 0}));
    assert!(file_windows(&h).is_empty());
    assert_eq!(*opened.lock().unwrap(), ["other.eml"]);
}

#[test]
fn a_hostile_or_oversized_attached_message_is_refused_or_shown_never_a_panic() {
    let too_large = vec![b'x'; usize::try_from(crate::opened_message::MAX_BYTES).unwrap() + 1];
    let (mut h, opened) = window_with(vec![
        // Not a message at all.
        Attachment::new("junk.eml", "message/rfc822", (0..=255u8).cycle().take(5000).collect()),
        // Nothing.
        Attachment::new("empty.eml", "message/rfc822", Vec::new()),
        // What a mailbox file begins with: never read as one.
        Attachment::new("index.eml", "message/rfc822", [mailcraft_engine::io::INDEX_MAGIC.as_slice(), b"{}"].concat()),
        Attachment::new("large.eml", "message/rfc822", too_large),
    ]);
    // Garbage and nothing show as what little they are.
    for index in [0, 1] {
        h.state_mut().run("mail.openAttachment", json!({"id": A, "index": index})).unwrap();
    }
    let e = h.state_mut().run("mail.openAttachment", json!({"id": A, "index": 2})).unwrap_err();
    assert!(e.contains("index.eml can't be read as a message") && e.contains("Save As"), "{e}");
    let e = h.state_mut().run("mail.openAttachment", json!({"id": A, "index": 3})).unwrap_err();
    assert!(e.contains("larger than 64 MB") && e.contains("Save As"), "{e}");
    h.run_steps(3);
    assert_eq!(file_windows(&h).len(), 2);
    assert!(opened.lock().unwrap().is_empty());
}

/// A mailbox file from before #3112, whose message carries two attached messages of one subject
/// and one with none, each kept as `message.eml` and on disk; opened again, in a session.
fn kept_from_before(name: &str) -> (mailcraft_engine::Session, u64, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("mailcraft-attached-before-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mailbox.mailcraft");
    let part = |subject: &str| {
        let padding = "More of the inner text, so that it is kept as a file of its own.\r\n".repeat(40);
        format!("--b\r\nContent-Type: message/rfc822\r\n\r\nFrom: Kit <kit@example.org>\r\n{subject}\r\nInner.\r\n{padding}")
    };
    let eml = format!(
        "From: Caroline <caroline@example.org>\r\nTo: Avery <avery@example.org>\r\nSubject: FW: both\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/plain\r\n\r\nBoth attached.\r\n{}{}{}--b--\r\n",
        part("Subject: Quarterly figures\r\n"),
        part("Subject: Quarterly figures\r\n"),
        part(""),
    );
    let mut s = mailcraft_engine::Session::empty();
    let id = s.run("file.import", &json!({"name": "in.eml", "data": mailcraft_engine::cmd::base64_encode(eml.as_bytes())})).unwrap()["ids"][0]
        .as_u64()
        .unwrap();
    for a in &mut s.mailbox.message_mut(id).unwrap().attachments {
        a.name = "message.eml".into();
    }
    s.run("file.save", &json!({"path": path})).unwrap();
    let mut opened = mailcraft_engine::Session::empty();
    opened.run("file.open", &json!({"path": path})).unwrap();
    assert!(opened.mailbox.message(id).unwrap().attachments.iter().all(|a| a.data.is_empty()), "on disk");
    (opened, id, dir)
}

#[test]
fn one_kept_from_before_is_shown_by_its_subject_read_once() {
    let (session, id, dir) = kept_from_before("pane");
    let mut h = testing::window("view.mail");
    let app = h.state_mut();
    let _ = app.execute("ui.dismissReminder", json!({"all": true}));
    app.session = session;
    app.run("mail.select", json!({"id": id})).unwrap();
    h.run_steps(60);
    for name in ["Quarterly figures.eml", "Quarterly figures (2).eml", "message.eml"] {
        assert!(h.query_by_label(name).is_some(), "{name}");
    }
    // Read once, not every frame.
    assert_eq!(h.state().session.attached_namings(), 1);
    // The stored message is left as it was.
    let m = h.state().session.mailbox.message(id).unwrap();
    assert!(m.attachments.iter().all(|a| a.name == "message.eml" && a.data.is_empty()));
    // Opened, it is its window's title, as any.
    h.state_mut().run("mail.openAttachment", json!({"id": id, "index": 1})).unwrap();
    h.run_steps(3);
    assert_eq!(file_windows(&h).first().map(|w| w["title"].clone()), Some(json!("Quarterly figures")));
    let _ = std::fs::remove_dir_all(dir);
}
