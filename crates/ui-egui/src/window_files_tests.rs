// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The files of a message in a window of a message file open and save from the window's memory
//! (#3112): the same gates as the reading pane's, nothing added to the mailbox, and an attached
//! message inside opening another window, within bounds.

use std::sync::{Arc, Mutex};

use egui::PointerButton;
use egui_kittest::kittest::{NodeT, Queryable};
use mailcraft_model::Attachment;
use serde_json::{Value, json};

use super::{MAX_DEPTH, MAX_HELD, OPEN, SAVE, SAVE_ALL};
use crate::people_view::testing::{self, Window, click};
use crate::reading::attachment_key;

/// A message of the sample mailbox that carries files.
const A: u64 = 13;

type Opened = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// An attached message carrying a PDF, a program, a Word file with macros and a message of its own.
fn inner() -> Vec<u8> {
    let file = |kind: &str, name: &str, base64: &str| {
        format!(
            "--in\r\nContent-Type: {kind}; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{base64}\r\n"
        )
    };
    format!(
        "From: Kit <kit@example.org>\r\nTo: Ada <ada@example.org>\r\nSubject: Figures\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"in\"\r\n\r\n\
         --in\r\nContent-Type: text/plain\r\n\r\nThe figures.\r\n{}{}{}--in\r\nContent-Type: message/rfc822\r\n\r\nFrom: Sam <sam@example.org>\r\nSubject: Deeper\r\n\r\nDeeper still.\r\n--in--\r\n",
        file("application/pdf", "figures.pdf", "JVBERi0xLjQ="),
        file("application/octet-stream", "setup.exe", "TVo="),
        file("application/vnd.ms-word.document.macroEnabled.12", "notes.docm", "UEs="),
    )
    .into_bytes()
}

/// The sample mailbox with `A` carrying [`inner`] as an attached message, opened in a window of
/// its own, and a host that notes what it is asked to open with another program. Answers the
/// window's number.
fn opened() -> (Window, Opened, u64) {
    let mut h = testing::window("view.mail");
    let app = h.state_mut();
    let _ = app.execute("ui.dismissReminder", json!({"all": true}));
    app.session.mailbox.message_mut(A).unwrap().attachments = vec![Attachment::new("Figures.eml", "message/rfc822", inner())];
    let opened: Opened = Default::default();
    let sink = opened.clone();
    app.services.open_file = Some(Box::new(move |name, bytes| {
        sink.lock().unwrap().push((name.to_string(), bytes.to_vec()));
        Ok(())
    }));
    app.run("mail.select", json!({"id": A})).unwrap();
    let window = app.run("mail.openAttachment", json!({"id": A, "index": 0})).unwrap()["window"].as_u64().unwrap();
    h.run_steps(8);
    (h, opened, window)
}

fn file_windows(h: &Window) -> Vec<Value> {
    crate::windows::inspect(h.state()).as_array().unwrap().iter().filter(|w| w["kind"] == "file").cloned().collect()
}

/// The index of the file called `name` in the window's message.
fn index_of(h: &Window, window: u64, name: &str) -> usize {
    let (m, _) = h.state().windows.file(window).unwrap();
    m.attachments.iter().position(|a| a.name == name).unwrap_or_else(|| panic!("no {name}"))
}

fn messages(h: &Window) -> usize {
    h.state().session.mailbox.messages.len()
}

#[test]
fn a_double_click_opens_a_file_from_the_window_s_memory() {
    let (mut h, opened, window) = opened();
    let before = messages(&h);
    let pdf = index_of(&h, window, "figures.pdf");
    let at = h.state().hit.rect_in(window, "attachment", attachment_key(0, pdf)).expect("the PDF's chip").center();
    click(&mut h, at, PointerButton::Primary, 2);
    h.run_steps(3);
    assert_eq!(*opened.lock().unwrap(), vec![("figures.pdf".to_string(), b"%PDF-1.4".to_vec())]);
    assert_eq!(messages(&h), before);
}

#[test]
fn its_arrow_opens_a_menu_of_what_applies_and_open_works() {
    let (mut h, opened, window) = opened();
    let pdf = index_of(&h, window, "figures.pdf");
    let drop = h.state().hit.rect_in(window, "attachmentMenu", attachment_key(0, pdf)).expect("the PDF's arrow").center();
    click(&mut h, drop, PointerButton::Primary, 1);
    let entry = |h: &Window, label: &str| {
        h.query_all_by_label_contains(label).find(|n| n.accesskit_node().label().is_some_and(|l| l.trim() == label)).map(|n| n.rect().center())
    };
    for label in ["Open", "Save As…", "Save All Attachments…"] {
        assert!(entry(&h, label).is_some(), "{label}");
    }
    assert!(entry(&h, "Remove Attachment").is_none());
    let open = entry(&h, "Open").unwrap();
    click(&mut h, open, PointerButton::Primary, 1);
    assert_eq!(opened.lock().unwrap().len(), 1);
}

#[test]
fn the_reading_pane_s_gates_hold() {
    let (mut h, opened, window) = opened();
    // A program is refused for what it is.
    let exe = index_of(&h, window, "setup.exe");
    let e = h.state_mut().run(OPEN, json!({"window": window, "index": exe})).unwrap_err();
    assert!(e.contains("doesn't open setup.exe") && e.contains("Save As"), "{e}");
    // A file with macros is asked about first; with the owner's yes it opens.
    let docm = index_of(&h, window, "notes.docm");
    assert!(super::question(h.state(), &json!({"window": window, "index": docm})).is_some());
    let _ = h.state_mut().run(OPEN, json!({"window": window, "index": docm}));
    assert!(testing::dialog(&h).is_some(), "asked first");
    assert!(opened.lock().unwrap().is_empty());
    h.state_mut().dialog = None;
    h.state_mut().run(OPEN, json!({"window": window, "index": docm, "confirmed": true})).unwrap();
    assert_eq!(opened.lock().unwrap().iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["notes.docm"]);
    // Named wrongly, nothing.
    for p in [json!({"index": 0}), json!({"window": window}), json!({"window": window, "index": 99}), json!({"window": 9999, "index": 0})] {
        assert!(h.state_mut().run(OPEN, p.clone()).is_err(), "{p}");
    }
}

#[test]
fn save_as_and_save_all_write_the_bytes() {
    let (mut h, _, window) = opened();
    let dir = std::env::temp_dir().join(format!("mailcraft-window-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = index_of(&h, window, "figures.pdf");
    let path = dir.join("saved.pdf");
    h.state_mut().run(SAVE, json!({"window": window, "index": pdf, "path": path})).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.4");
    // Where nothing can ask, the bytes are the answer.
    let r = h.state_mut().run(SAVE, json!({"window": window, "index": pdf})).unwrap();
    assert_eq!(
        (r["name"].as_str(), mailcraft_engine::cmd::base64_decode(r["data"].as_str().unwrap()).unwrap()),
        (Some("figures.pdf"), b"%PDF-1.4".to_vec())
    );
    // Save All: every file, never over one there already.
    std::fs::write(dir.join("figures.pdf"), b"mine").unwrap();
    let r = h.state_mut().run(SAVE_ALL, json!({"window": window, "path": dir})).unwrap();
    let names: Vec<&str> = r["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["figures (2).pdf", "setup.exe", "notes.docm", "Deeper.eml"]);
    assert_eq!(std::fs::read(dir.join("figures.pdf")).unwrap(), b"mine");
    assert_eq!(std::fs::read(dir.join("figures (2).pdf")).unwrap(), b"%PDF-1.4");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_attached_message_inside_opens_another_window_within_bounds() {
    let (mut h, opened, window) = opened();
    let before = messages(&h);
    let deeper = index_of(&h, window, "Deeper.eml");
    let r = h.state_mut().run(OPEN, json!({"window": window, "index": deeper})).unwrap();
    let second = r["window"].as_u64().unwrap();
    h.run_steps(3);
    assert!(file_windows(&h).iter().any(|w| w["id"] == json!(second) && w["title"] == "Deeper"));
    assert_eq!(h.state().windows.file(second).map(|(_, depth)| depth), Some(1));
    assert!(opened.lock().unwrap().is_empty());
    assert_eq!(messages(&h), before);
    // Too deep: refused, saying so.
    let (m, _) = h.state().windows.file(window).unwrap();
    let bytes = Arc::new(inner());
    let deep = h.state_mut().windows.add_file_at(m, bytes, MAX_DEPTH - 1).unwrap();
    let e = h.state_mut().run(OPEN, json!({"window": deep, "index": deeper})).unwrap_err();
    assert!(e.contains("nested too deep"), "{e}");
    // Past what the windows may hold in all: refused, saying so.
    h.state_mut().run("ui.closeWindow", json!({"all": true})).unwrap();
    let mut big = inner();
    let mut message = mailcraft_engine::io::parse_unfiled("a.eml", &big).unwrap();
    let padding = usize::try_from(MAX_HELD).unwrap();
    big.extend(std::iter::repeat_n(b'x', padding / 2));
    message.attachments.push(Attachment::new("Large.eml", "message/rfc822", big.clone()));
    let at = message.attachments.len() - 1;
    let holder = h.state_mut().windows.add_file_at(Arc::new(message), Arc::new(big), 0).unwrap();
    let e = h.state_mut().run(OPEN, json!({"window": holder, "index": at})).unwrap_err();
    assert!(e.contains("too large to open while these windows are open"), "{e}");
}
