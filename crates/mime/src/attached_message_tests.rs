// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! An attached message with no name of its own is named by its subject (#3112).

use proptest::prelude::*;

use crate::parse;

/// A message carrying each of `parts` (the part's header lines, then its content) in a
/// `multipart/mixed`, after a text part.
fn carrying(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut m = b"From: Ada <ada@example.org>\r\nTo: Bob <bob@example.org>\r\nSubject: FW: two of them\r\nMIME-Version: 1.0\r\n\
          Content-Type: multipart/mixed; boundary=\"outer\"\r\n\r\n--outer\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n"
        .to_vec();
    for (fields, content) in parts {
        m.extend_from_slice(format!("--outer\r\n{fields}\r\n\r\n").as_bytes());
        m.extend_from_slice(content);
        m.extend_from_slice(b"\r\n");
    }
    m.extend_from_slice(b"--outer--\r\n");
    m
}

/// An attached message of `header` (its lines, each with its CRLF), as Outlook's forward as an
/// attachment sends it: `message/rfc822`, no name.
fn attached(header: &str) -> (&'static str, Vec<u8>) {
    ("Content-Type: message/rfc822", format!("{header}From: Kit <kit@example.org>\r\n\r\nInner text.\r\n").into_bytes())
}

fn names(bytes: &[u8]) -> Vec<String> {
    parse(bytes).attachments.into_iter().map(|a| a.name).collect()
}

#[test]
fn an_attached_message_is_named_by_its_subject() {
    let m = parse(&carrying(&[attached("Subject: Quarterly figures\r\n")]));
    let [a] = m.attachments.as_slice() else { panic!("{} attachments", m.attachments.len()) };
    assert_eq!((a.name.as_str(), a.mime.as_str()), ("Quarterly figures.eml", "message/rfc822"));
    // The part is the message whole, as before.
    assert!(a.data.starts_with(b"Subject: Quarterly figures\r\n"));
}

#[test]
fn one_with_no_subject_is_message_eml() {
    for header in ["", "Subject:\r\n", "Subject:    \r\n", "Subject: ...\r\n", "Subject: :/\\?\r\n", "Subject: \u{202e}\u{200b}\r\n"] {
        assert_eq!(names(&carrying(&[attached(header)])), ["message.eml"], "{header:?}");
    }
    // Nothing but the part's own header, or nothing at all.
    assert_eq!(names(&carrying(&[("Content-Type: message/rfc822", Vec::new())])), ["message.eml"]);
}

#[test]
fn the_subject_is_decoded() {
    // An encoded-word in another character set (KOI8-R, as #2167's message had it).
    assert_eq!(names(&carrying(&[attached("Subject: =?koi8-r?B?79TexdQgLSDw0s/Fy9Q=?=\r\n")])), ["Отчет - Проект.eml"]);
    assert_eq!(names(&carrying(&[attached("Subject: =?utf-8?B?UsOpc3Vtw6kgZsO8ciBab8Or?=\r\n")])), ["Résumé für Zoë.eml"]);
    // Raw UTF-8, which some senders write.
    assert_eq!(names(&carrying(&[attached("Subject: Café menu\r\n")])), ["Café menu.eml"]);
}

#[test]
fn the_subject_is_made_a_file_name() {
    let cases = [
        // What a folder can't have in a name, and a slash, which would read as a folder.
        ("Re: Q3/Q4 figures?", "Re_ Q3_Q4 figures_.eml"),
        ("a\\b <c> \"d\" e|f*g", "a_b _c_ _d_ e_f_g.eml"),
        // Leading dots and dashes (a hidden file, an option) and trailing dots go.
        ("..hidden", "hidden.eml"),
        ("--help", "help.eml"),
        ("Done...", "Done.eml"),
        // A right-to-left override can't turn the name round.
        ("invoice\u{202e}fdp.exe", "invoice_fdp.exe.eml"),
    ];
    for (subject, name) in cases {
        assert_eq!(names(&carrying(&[attached(&format!("Subject: {subject}\r\n"))])), [name], "{subject:?}");
    }
    // Folded over lines and spaced out: one space between words.
    assert_eq!(names(&carrying(&[attached("Subject: Plans for\r\n\tthe   week\r\n")])), ["Plans for the week.eml"]);
    // At most 80 characters of it.
    let long = "x".repeat(300);
    assert_eq!(names(&carrying(&[attached(&format!("Subject: {long}\r\n"))])), [format!("{}.eml", "x".repeat(80))]);
}

#[test]
fn attached_messages_of_the_same_subject_have_names_of_their_own() {
    let one = || attached("Subject: Weekly report\r\n");
    assert_eq!(
        names(&carrying(&[one(), attached("Subject: weekly REPORT\r\n"), one()])),
        ["Weekly report.eml", "weekly REPORT (2).eml", "Weekly report (3).eml"]
    );
    // A name the sender gave one is kept as it is, and passed over.
    let named = ("Content-Type: message/rfc822; name=\"Weekly report (2).eml\"", b"Subject: Other\r\n\r\nx".to_vec());
    assert_eq!(names(&carrying(&[one(), named, one()])), ["Weekly report.eml", "Weekly report (2).eml", "Weekly report (3).eml"]);
    // Those with no subject stay `message.eml`, as unnamed files of a kind are named alike.
    assert_eq!(names(&carrying(&[attached(""), attached("")])), ["message.eml", "message.eml"]);
}

#[test]
fn a_name_of_its_own_is_kept() {
    let named = ("Content-Type: message/rfc822; name=\"postacert.eml\"", b"Subject: Notice\r\n\r\nx".to_vec());
    assert_eq!(names(&carrying(&[named])), ["postacert.eml"]);
    let disposed = ("Content-Type: message/rfc822\r\nContent-Disposition: attachment; filename=\"kept.eml\"", b"Subject: Notice\r\n\r\nx".to_vec());
    assert_eq!(names(&carrying(&[disposed])), ["kept.eml"]);
}

#[test]
fn one_sent_in_base64_is_named_by_its_subject() {
    let inner = mailcraft_charset::base64::STANDARD.encode(b"Subject: Sent as base64\r\n\r\nInner.\r\n");
    let part = ("Content-Type: message/rfc822\r\nContent-Transfer-Encoding: base64", inner.into_bytes());
    assert_eq!(names(&carrying(&[part])), ["Sent as base64.eml"]);
}

#[test]
fn only_the_start_of_an_attached_message_is_read_for_its_subject() {
    // A header longer than what is read, the subject past it: not read, not guessed at.
    let padding: String = (0..2000).map(|i| format!("X-Pad-{i}: {}\r\n", "p".repeat(40))).collect();
    assert_eq!(names(&carrying(&[attached(&format!("{padding}Subject: Too far\r\n"))])), ["message.eml"]);
    // One cut short by that bound, last of what was read: it might not be whole, so it isn't used.
    let room = crate::parse::MAX_ATTACHED_HEADER - "Subject: ".len() - 10;
    let filler = format!("X-Fill: {}\r\n", "f".repeat(room - "X-Fill: \r\n".len()));
    assert_eq!(filler.len() + "Subject: ".len() + 10, crate::parse::MAX_ATTACHED_HEADER);
    let header = format!("{filler}Subject: Cut short here and on\r\n");
    assert_eq!(names(&carrying(&[attached(&header)])), ["message.eml"]);
    // One that fits whole, in a header that runs on past the bound, is used.
    let header = format!("Subject: Early\r\n{padding}");
    assert_eq!(names(&carrying(&[attached(&header)])), ["Early.eml"]);
    // A very large attached message is read no further.
    let mut big = b"Subject: Large\r\n\r\n".to_vec();
    big.resize(8 << 20, b'z');
    assert_eq!(names(&carrying(&[("Content-Type: message/rfc822", big)])), ["Large.eml"]);
}

#[test]
fn many_attached_messages_of_one_subject_are_named_quickly() {
    let parts = vec![attached("Subject: Same\r\n"); 900];
    let started = std::time::Instant::now();
    let got = names(&carrying(&parts));
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    assert_eq!(got.len(), 900);
    assert_eq!(got.first().map(String::as_str), Some("Same.eml"));
    assert_eq!(got.last().map(String::as_str), Some("Same (900).eml"));
    let distinct: std::collections::HashSet<_> = got.iter().map(|n| n.to_lowercase()).collect();
    assert_eq!(distinct.len(), 900);
}

#[test]
fn an_attached_message_inside_one_is_named_when_that_one_is_read() {
    // The inner one is not opened at the outer one's reading: only once it is read itself.
    let deepest = "Subject: Deepest\r\n\r\nx\r\n";
    let middle = format!(
        "Subject: Middle\r\nContent-Type: multipart/mixed; boundary=\"mid\"\r\n\r\n--mid\r\nContent-Type: text/plain\r\n\r\nm\r\n--mid\r\nContent-Type: message/rfc822\r\n\r\n{deepest}--mid--\r\n"
    );
    let outer = parse(&carrying(&[("Content-Type: message/rfc822", middle.into_bytes())]));
    let [a] = outer.attachments.as_slice() else { panic!("{} attachments", outer.attachments.len()) };
    assert_eq!(a.name, "Middle.eml");
    assert_eq!(names(&a.data), ["Deepest.eml"]);
}

proptest! {
    // Whatever an attached message holds, reading it for a name never panics, and the name is
    // one: not empty, no folder in it, no line break, ending `.eml`.
    #[test]
    fn any_attached_message_gets_a_name(bytes in proptest::collection::vec(any::<u8>(), 0..400), subject in "\\PC{0,120}") {
        for content in [[format!("Subject: {subject}\r\n\r\n").as_bytes(), &bytes].concat(), bytes] {
            let got = names(&carrying(&[("Content-Type: message/rfc822\r\nContent-Transfer-Encoding: binary", content)]));
            for name in got {
                prop_assert!(name.ends_with(".eml") && name.len() > 4, "{name:?}");
                prop_assert!(!name.contains(['/', '\\', '\r', '\n', '\0']), "{name:?}");
                prop_assert!(name.chars().count() <= 80 + 4 + 8, "{name:?}");
            }
        }
    }
}
