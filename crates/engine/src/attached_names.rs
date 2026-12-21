// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Attached messages kept from before #3112, still under the name one that came without any was
//! given (`message.eml`): they are shown, listed, saved and opened under their subject, as mail
//! read now is named ([`mailcraft_mime::AttachedMessageNamer`]: the same cleaning, numbering and
//! bound). The stored message is never written for it: the names are worked out from the bytes
//! the mailbox keeps, once a message, and kept in memory for the session.
//!
//! The reading pane works them out where it brings in what a message it shows needs
//! ([`Session::load_for_display`]), and asks for them every frame without reading anything
//! ([`Session::attachment_name`]): until then, one kept on disk shows its stored name. What an
//! agent is told, and what a file is saved or opened under, reads them in when it must
//! ([`Session::attachment_names`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use mailcraft_model::{Attachment, Id, Message};

use crate::session::{Part, Session};

/// Most messages whose names are kept at once; past it the oldest are worked out again when
/// asked for.
const MAX_KEPT: usize = 10_000;

/// The names of one message's attachments, and what they were worked out from (each
/// attachment's stored name, kind and size), so that a message whose files have changed since
/// is worked out again.
#[derive(Debug)]
pub(crate) struct Named {
    from: Vec<(String, String, usize)>,
    names: Arc<Vec<String>>,
}

impl Named {
    fn is_of(&self, m: &Message) -> bool {
        self.from.len() == m.attachments.len()
            && self.from.iter().zip(&m.attachments).all(|((name, mime, size), a)| *name == a.name && *mime == a.mime && *size == a.size())
    }
}

/// The names worked out this session, by message.
pub(crate) type NamedCache = std::sync::Mutex<HashMap<Id, Named>>;

/// Whether `a` is an attached message still under the name one that came without any is given
/// ([`mailcraft_mime::UNNAMED_MESSAGE`]): its subject may name it.
pub fn unnamed_message(a: &Attachment) -> bool {
    a.is_message() && a.name.eq_ignore_ascii_case(mailcraft_mime::UNNAMED_MESSAGE)
}

/// The names of `m`'s attachments, each attached message still unnamed named from its bytes as
/// `read` gives them (`None`: they can't be had, and it keeps its stored name).
fn work_out(m: &Message, read: impl Fn(usize, &Attachment) -> Option<Arc<Vec<u8>>>) -> Vec<String> {
    let mut namer = mailcraft_mime::AttachedMessageNamer::default();
    let mut names: Vec<String> = Vec::with_capacity(m.attachments.len());
    for (index, a) in m.attachments.iter().enumerate() {
        let name = match unnamed_message(a).then(|| read(index, a)).flatten() {
            Some(bytes) => {
                let earlier = &names;
                namer.name(&bytes, |name| earlier.iter().any(|e| e.eq_ignore_ascii_case(name)))
            }
            None => a.name.clone(),
        };
        names.push(name);
    }
    names
}

impl Session {
    /// The name attachment `index` of `m` is shown under, without reading anything from disk:
    /// its stored name, but for an attached message still unnamed ([`unnamed_message`]), whose
    /// subject names it once that has been worked out ([`Session::attachment_names`]), or at once
    /// when its bytes are in memory. `None` when `m` has no such attachment.
    pub fn attachment_name(&self, m: &Message, index: usize) -> Option<String> {
        let a = m.attachments.get(index)?;
        if m.id == 0 || !m.attachments.iter().any(unnamed_message) {
            return Some(a.name.clone());
        }
        if let Some(names) = self.named(m) {
            return names.get(index).cloned().or_else(|| Some(a.name.clone()));
        }
        // All in memory: nothing to wait for.
        if m.attachments.iter().filter(|a| unnamed_message(a)).all(|a| a.is_loaded()) {
            let names = self.remember(m, work_out(m, |_, a| Some(a.data.clone())));
            return names.get(index).cloned().or_else(|| Some(a.name.clone()));
        }
        Some(a.name.clone())
    }

    /// The names of `m`'s attachments, by index, as [`Session::attachment_name`] gives them, the
    /// bytes of an attached message still unnamed read from where the mailbox keeps them when
    /// they aren't in memory (once a message: what is worked out is kept). For what an agent is
    /// told and what a file is saved or opened under.
    pub fn attachment_names(&self, m: &Message) -> Arc<Vec<String>> {
        if m.id == 0 || !m.attachments.iter().any(unnamed_message) {
            return Arc::new(m.attachments.iter().map(|a| a.name.clone()).collect());
        }
        if let Some(names) = self.named(m) {
            return names;
        }
        let names = work_out(m, |index, a| if a.is_loaded() { Some(a.data.clone()) } else { self.content(m.id, Part::Attachment(index)).ok() });
        self.remember(m, names)
    }

    /// Whether message `m` has an attached message still unnamed, kept on disk, whose name
    /// isn't worked out yet ([`Session::needs_load_for_display`]). (One in memory is named as it
    /// is asked for.)
    pub(crate) fn names_wanted(&self, m: &Message) -> bool {
        m.id != 0 && m.attachments.iter().any(|a| unnamed_message(a) && !a.is_loaded()) && self.named(m).is_none()
    }

    /// How many times this session has worked out the names of a message's attachments (for the
    /// tests: the reading pane must not do it every frame).
    pub fn attached_namings(&self) -> usize {
        self.attached_namings.load(Ordering::Relaxed)
    }

    fn named(&self, m: &Message) -> Option<Arc<Vec<String>>> {
        let kept = self.attached_names.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.get(&m.id).filter(|n| n.is_of(m)).map(|n| n.names.clone())
    }

    fn remember(&self, m: &Message, names: Vec<String>) -> Arc<Vec<String>> {
        self.attached_namings.fetch_add(1, Ordering::Relaxed);
        let names = Arc::new(names);
        let mut kept = self.attached_names.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.len() >= MAX_KEPT && !kept.contains_key(&m.id) {
            kept.clear();
        }
        let from = m.attachments.iter().map(|a| (a.name.clone(), a.mime.clone(), a.size())).collect();
        kept.insert(m.id, Named { from, names: names.clone() });
        names
    }
}
