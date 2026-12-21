// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Attached messages kept from before #3112 as `message.eml` are shown, listed and saved under
//! their subject, worked out once from the bytes kept on disk, and the stored message is left as
//! it was.

use serde_json::json;

use crate::Session;
use crate::import_pst_memory_tests::Temp;
use mailcraft_model::Id;

fn inner(header: &str) -> String {
    // (Past what the mailbox keeps inside its index, so that it is kept on disk.)
    let padding = "More of the inner text, so that it is kept as a file of its own.\r\n".repeat(40);
    format!("From: Kit <kit@example.org>\r\nTo: Ada <ada@example.org>\r\n{header}\r\nInner text.\r\n{padding}")
}

/// A message carrying two attached messages of one subject, one with none, and a file, saved as
/// a mailbox from before #3112 kept them (every attached message `message.eml`), and opened again
/// from that file: the attachments are on disk, not in memory.
fn old_mailbox(dir: &Temp) -> (Session, Id) {
    let part = |content: &str| format!("--b\r\nContent-Type: message/rfc822\r\n\r\n{content}");
    let eml = format!(
        "From: Ada <ada@example.org>\r\nTo: Bob <bob@example.org>\r\nSubject: FW: three\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/plain\r\n\r\nAll attached.\r\n{}{}{}\
         --b\r\nContent-Type: application/pdf; name=\"report.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--b--\r\n",
        part(&inner("Subject: =?utf-8?B?UXVhcnRlcmx5IGZpZ3VyZXM=?=\r\n")),
        part(&inner("Subject: Quarterly figures\r\n")),
        part(&inner("")),
    );
    let mut s = Session::empty();
    let r = s.run("file.import", &json!({"name": "in.eml", "data": crate::cmd::base64_encode(eml.as_bytes())})).unwrap();
    let id = r["ids"][0].as_u64().unwrap();
    // As an older MailCraft kept them.
    for a in &mut s.mailbox.message_mut(id).unwrap().attachments {
        if a.is_message() {
            a.name = "message.eml".into();
        }
    }
    s.run("file.save", &json!({"path": dir.mailbox()})).unwrap();
    let mut opened = Session::empty();
    opened.run("file.open", &json!({"path": dir.mailbox()})).unwrap();
    let m = opened.mailbox.message(id).unwrap();
    let kept: Vec<(bool, usize)> = m.attachments.iter().map(|a| (a.kept.is_some(), a.data.len())).collect();
    assert!(m.attachments.iter().filter(|a| a.is_message()).all(|a| a.kept.is_some() && a.data.is_empty()), "on disk: {kept:?}");
    (opened, id)
}

fn shown(s: &Session, id: Id) -> Vec<String> {
    let m = s.mailbox.message(id).unwrap();
    (0..m.attachments.len()).map(|i| s.attachment_name(m, i).unwrap()).collect()
}

fn stored(s: &Session, id: Id) -> Vec<String> {
    s.mailbox.message(id).unwrap().attachments.iter().map(|a| a.name.clone()).collect()
}

const NAMED: [&str; 4] = ["Quarterly figures.eml", "Quarterly figures (2).eml", "message.eml", "report.pdf"];

#[test]
fn shown_by_subject_once_the_message_is_shown_and_read_once() {
    let dir = Temp::new("attached-names-shown");
    let (mut s, id) = old_mailbox(&dir);
    // Before it is shown nothing is read: the stored names.
    assert_eq!(shown(&s, id), ["message.eml", "message.eml", "message.eml", "report.pdf"]);
    assert_eq!(s.attached_namings(), 0);
    // Showing it brings in what it needs, and works the names out.
    assert!(s.needs_load_for_display(id));
    s.load_for_display(id).unwrap();
    assert_eq!(s.attached_namings(), 1);
    // Then every frame asks without reading again.
    for _ in 0..100 {
        assert!(!s.needs_load_for_display(id));
        assert_eq!(shown(&s, id), NAMED);
    }
    assert_eq!(s.attached_namings(), 1);
    // The stored message is as it was, and nothing is to be saved.
    assert_eq!(stored(&s, id), ["message.eml", "message.eml", "message.eml", "report.pdf"]);
    assert!(!s.dirty);
    // The attached messages are still on disk: only their names were read.
    assert!(s.mailbox.message(id).unwrap().attachments.iter().filter(|a| a.is_message()).all(|a| a.data.is_empty()));
}

#[test]
fn agents_and_save_as_have_the_same_names() {
    let dir = Temp::new("attached-names-agents");
    let (mut s, id) = old_mailbox(&dir);
    // Asked before the window has shown it: read from disk for the answer.
    let got = s.run("mail.get", &json!({"id": id})).unwrap();
    let names: Vec<&str> = got["attachments"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(names, NAMED);
    // As a list gives it (`list_messages`).
    assert_eq!(crate::cmd::message_summary(&s, s.mailbox.message(id).unwrap())["attachments"], json!(NAMED));
    assert_eq!(s.run("mail.saveAttachment", &json!({"id": id, "index": 1})).unwrap()["name"], "Quarterly figures (2).eml");
    let all = s.run("mail.saveAllAttachments", &json!({"id": id})).unwrap();
    let saved: Vec<&str> = all["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(saved, NAMED);
    // Worked out once for all of them.
    assert_eq!(s.attached_namings(), 1);
    assert_eq!(stored(&s, id), ["message.eml", "message.eml", "message.eml", "report.pdf"]);
}

#[test]
fn a_message_whose_files_change_is_named_again() {
    let dir = Temp::new("attached-names-change");
    let (mut s, id) = old_mailbox(&dir);
    s.load_for_display(id).unwrap();
    assert_eq!(shown(&s, id), NAMED);
    // The first goes: the other of that subject is the first of it now.
    s.run("mail.removeAttachment", &json!({"id": id, "index": 0})).unwrap();
    s.load_for_display(id).unwrap();
    assert_eq!(shown(&s, id), ["Quarterly figures.eml", "message.eml", "report.pdf"]);
}

#[test]
fn names_in_memory_need_no_disk_and_a_name_of_its_own_is_left_alone() {
    // Imported and never saved: its attached messages are in memory. Named the old way, they are
    // named at once, with no disk and no wait.
    let eml = |part: &str| {
        format!(
            "From: Ada <ada@example.org>\r\nSubject: FW\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nx\r\n--b\r\n{part}\r\n\r\n{}--b--\r\n",
            inner("Subject: In memory\r\n")
        )
    };
    let mut s = Session::empty();
    let import = |s: &mut Session, text: String| {
        s.run("file.import", &json!({"name": "in.eml", "data": crate::cmd::base64_encode(text.as_bytes())})).unwrap()["ids"][0].as_u64().unwrap()
    };
    let id = import(&mut s, eml("Content-Type: message/rfc822"));
    s.mailbox.message_mut(id).unwrap().attachments[0].name = "message.eml".into();
    assert!(!s.needs_load_for_display(id));
    assert_eq!(shown(&s, id), ["In memory.eml"]);
    assert_eq!(shown(&s, id), ["In memory.eml"]);
    assert_eq!(s.attached_namings(), 1);
    // A name of its own is never worked out at all.
    let other = import(&mut s, eml("Content-Type: message/rfc822; name=\"postacert.eml\""));
    assert_eq!(shown(&s, other), ["postacert.eml"]);
    assert!(!s.needs_load_for_display(other));
    // Nor is a file of another kind that happens to be called `message.eml`.
    s.mailbox.message_mut(other).unwrap().attachments[0].mime = "application/octet-stream".into();
    s.mailbox.message_mut(other).unwrap().attachments[0].name = "message.eml".into();
    assert_eq!(shown(&s, other), ["message.eml"]);
    assert_eq!(s.attached_namings(), 1);
    let m = s.mailbox.message(id).unwrap();
    assert_eq!(crate::cmd::message_summary(&s, m)["attachments"], json!(["In memory.eml"]));
}
