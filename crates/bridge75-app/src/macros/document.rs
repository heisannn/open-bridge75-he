//! The macros of the connected keyboard as this app knows them.
//!
//! The keyboard can't report its macros, so when it connects the app shows the macros it last
//! wrote to that keyboard ([`KeyboardStore`]), or ten empty ones if it never wrote any. Every
//! change is shown at once and all ten slots are written, as the keyboard only takes them
//! together. Changes made while a write is in flight are written together once it ends, so a
//! quick series of changes does not queue one flash write each. The macros are stored once the
//! keyboard has taken them.

use std::collections::BTreeSet;

use bridge75_core::macros::Macro;
use bridge75_core::profile::MacroSlot;
use gpui_kit::{Context, Entity, SharedString, Subscription, Task};
use rust_i18n::t;

use super::slots::{Edit, MacroDraft, MacroSlots, SLOTS};
use crate::document::Loadable;
use crate::session::{ConnectionId, RequestError, Session, SessionEvent, SessionState};
use crate::store::{KeyboardStore, keyboard_id};

/// The macros of one connected keyboard.
pub struct LoadedMacros {
    /// Names the keyboard's file in the store.
    keyboard: String,
    slots: MacroSlots,
    /// Whether the macros came from the store, rather than being empty because this app never
    /// wrote any.
    stored: bool,
}

impl LoadedMacros {
    fn new(keyboard: String, stored: Option<Vec<MacroSlot>>) -> Self {
        LoadedMacros {
            keyboard,
            slots: stored
                .as_deref()
                .map(MacroSlots::from_profile)
                .unwrap_or_default(),
            stored: stored.is_some(),
        }
    }

    pub fn get(&self, slot: usize) -> &MacroDraft {
        self.slots.get(slot)
    }

    /// Whether this app wrote macros to the keyboard before, so the macros shown are what the
    /// keyboard has unless another tool changed them since.
    pub fn is_stored(&self) -> bool {
        self.stored
    }

    pub fn has_events(&self) -> bool {
        self.slots.has_events()
    }
}

pub struct MacroDocument {
    session: Entity<Session>,
    store: KeyboardStore,
    /// The connection the macros belong to.
    connection: Option<ConnectionId>,
    macros: Loadable<LoadedMacros>,
    /// Counts every change, so a finished write can tell whether newer changes are waiting.
    revision: u64,
    /// The newest revision the keyboard has taken.
    written: u64,
    /// The revision being written, while a write is in flight.
    writing: Option<u64>,
    write_error: Option<SharedString>,
    save_error: Option<SharedString>,
    /// Keyboards whose latest write did not end in success. The keyboard erases its macros
    /// when a write starts, so such a keyboard may have lost some of them, while the store
    /// still has the ones written before.
    unfinished: BTreeSet<String>,
    _write: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl MacroDocument {
    pub fn new(session: Entity<Session>, store: KeyboardStore, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&session, |this, _, event, cx| match event {
            SessionEvent::Connected(connection) => this.load(*connection, cx),
            SessionEvent::Disconnected => this.clear(cx),
            SessionEvent::Travel(_) | SessionEvent::Calibration(_) => {}
        });
        let mut document = MacroDocument {
            session: session.clone(),
            store,
            connection: None,
            macros: Loadable::Idle,
            revision: 0,
            written: 0,
            writing: None,
            write_error: None,
            save_error: None,
            unfinished: BTreeSet::new(),
            _write: None,
            _subscriptions: vec![subscription],
        };
        if let Some(connection) = session.read(cx).connection() {
            document.load(connection, cx);
        }
        document
    }

    pub fn macros(&self) -> &Loadable<LoadedMacros> {
        &self.macros
    }

    /// Why the latest write failed. Cleared once a write succeeds.
    pub fn write_error(&self) -> Option<&SharedString> {
        self.write_error.as_ref()
    }

    /// Why the macros the keyboard took couldn't be stored on this computer.
    pub fn save_error(&self) -> Option<&SharedString> {
        self.save_error.as_ref()
    }

    pub fn has_undo_history(&self) -> bool {
        self.macros
            .loaded()
            .is_some_and(|m| m.slots.has_undo_history())
    }

    /// Reads the stored macros again for the current connection.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(connection) = self.session.read(cx).connection() {
            self.load(connection, cx);
        }
    }

    /// Shows the macros stored for the keyboard of `connection`. Nothing is read from the
    /// keyboard, as it can't report them.
    fn load(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        self.connection = Some(connection);
        self.writing = None;
        self.write_error = None;
        self.save_error = None;
        self._write = None;
        self.written = self.revision;
        let serial = match self.session.read(cx).state() {
            SessionState::Connected { info, .. } => info.serial.clone(),
            _ => None,
        };
        let keyboard = keyboard_id(serial.as_deref());
        if self.unfinished.contains(&keyboard) {
            self.write_error = Some(t!("macros.write_unfinished").into());
            // The keyboard has not taken what is shown, so writing again sends it.
            self.revision += 1;
        }
        self.macros = match self.store.load(&keyboard) {
            Ok(profile) => {
                Loadable::Loaded(LoadedMacros::new(keyboard, profile.and_then(|p| p.macros)))
            }
            Err(e) => Loadable::Failed(e.to_string().into()),
        };
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.connection = None;
        self.macros = Loadable::Idle;
        self.writing = None;
        self.write_error = None;
        self.save_error = None;
        self._write = None;
        cx.notify();
    }

    /// Applies `edit` to the macro in `slot` and writes the macros.
    pub fn edit(&mut self, slot: usize, edit: Edit, cx: &mut Context<Self>) {
        let Some(macros) = self.macros.loaded_mut() else {
            return;
        };
        if macros.slots.apply(slot, edit) {
            self.changed(cx);
        }
    }

    /// Puts back what the newest change replaced and writes the macros. Returns the slot it
    /// changed back.
    pub fn undo(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let slot = self.macros.loaded_mut()?.slots.undo()?;
        self.changed(cx);
        Some(slot)
    }

    /// Writes the macros again after a failed write.
    pub fn retry_write(&mut self, cx: &mut Context<Self>) {
        self.write_error = None;
        // A failed write leaves `written` behind `revision`, so this writes again.
        self.write(cx);
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        self.write(cx);
        cx.notify();
    }

    /// Starts writing the current macros, unless a write is in flight; that one starts the
    /// next write when it ends.
    fn write(&mut self, cx: &mut Context<Self>) {
        let (Some(connection), Some(macros)) = (self.connection, self.macros.loaded()) else {
            return;
        };
        if self.writing.is_some() || self.written == self.revision {
            return;
        }
        let revision = self.revision;
        let profile = macros.slots.profile();
        let slots: [Option<Macro>; SLOTS] = macros.slots.build();
        self.unfinished.insert(macros.keyboard.clone());
        self.writing = Some(revision);
        // The keyboard takes each slot only when all of its packets arrive exactly once, so
        // the device sends them once each and the write is never repeated on its own.
        let write = self.session.update(cx, |session, cx| {
            session.run(move |device| device.write_macros(&slots), cx)
        });
        self._write = Some(cx.spawn(async move |this, cx| {
            let result = write.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_write(connection, revision, profile, result, cx)
            });
        }));
    }

    fn finish_write(
        &mut self,
        connection: ConnectionId,
        revision: u64,
        profile: Vec<MacroSlot>,
        result: Result<(), RequestError>,
        cx: &mut Context<Self>,
    ) {
        if self.connection != Some(connection) {
            return;
        }
        self.writing = None;
        match result {
            Ok(()) => {
                self.written = revision;
                self.write_error = None;
                if let Some(macros) = self.macros.loaded_mut() {
                    self.unfinished.remove(&macros.keyboard);
                    macros.stored = true;
                    self.save_error = self
                        .store
                        .update(&macros.keyboard, |p| p.macros = Some(profile))
                        .err()
                        .map(|e| e.to_string().into());
                }
                // Changes made during the write.
                self.write(cx);
            }
            // The keyboard erases its macros when a write starts and saves each slot as it
            // arrives, so after a write that stopped part way it may have some of the new
            // macros and empty slots. Writing again replaces them all.
            Err(e) => self.write_error = Some(e.to_string().into()),
        }
        cx.notify();
    }
}

#[cfg(test)]
impl MacroDocument {
    /// A document whose macros were loaded from connection 1 of a session with no keyboard
    /// behind it, so nothing a test does can reach a real keyboard.
    pub fn for_test(
        stored: Option<Vec<MacroSlot>>,
        store: KeyboardStore,
        cx: &mut Context<Self>,
    ) -> Self {
        use gpui_kit::AppContext as _;

        let session = cx.new(|_| Session::detached());
        let mut document = MacroDocument::new(session, store, cx);
        document.connection = Some(ConnectionId::for_test(1));
        // The name the detached session's keyboard has, so loading again finds the same file.
        let keyboard = keyboard_id(None);
        document.macros = Loadable::Loaded(LoadedMacros::new(keyboard, stored));
        document
    }
}

#[cfg(test)]
mod tests {
    use bridge75_core::hid::Usage;
    use bridge75_core::macros::MacroTarget;
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::*;

    fn connection() -> ConnectionId {
        ConnectionId::for_test(1)
    }

    fn a() -> MacroTarget {
        MacroTarget::Key(Usage(0x04))
    }

    fn loaded(cx: &mut TestAppContext) -> Entity<MacroDocument> {
        cx.new(|cx| MacroDocument::for_test(None, KeyboardStore::none(), cx))
    }

    #[gpui_kit::test]
    fn changes_during_a_write_are_written_together_afterwards(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::AddTap(a()), cx);
            assert_eq!(document.writing, Some(1));
            document.edit(1, Edit::AddTap(a()), cx);
            document.edit(2, Edit::AddTap(a()), cx);
            assert_eq!(document.writing, Some(1));

            document.finish_write(connection(), 1, Vec::new(), Ok(()), cx);
            assert_eq!(document.written, 1);
            assert_eq!(document.writing, Some(3));
            assert!(document.macros().loaded().unwrap().is_stored());
        });
    }

    #[gpui_kit::test]
    fn a_failed_write_keeps_the_macros_and_can_be_retried(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::AddTap(a()), cx);
            let error = RequestError::Device(bridge75_device::Error::Timeout("write".into()));
            document.finish_write(connection(), 1, Vec::new(), Err(error), cx);
            assert!(document.write_error().is_some());
            assert_eq!(document.macros().loaded().unwrap().get(0).events.len(), 2);
            assert!(!document.macros().loaded().unwrap().is_stored());

            document.retry_write(cx);
            assert!(document.write_error().is_none());
            assert_eq!(document.writing, Some(1));
        });
    }

    #[gpui_kit::test]
    fn undo_writes_the_previous_macro(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(7, Edit::AddTap(a()), cx);
            assert_eq!(document.undo(cx), Some(7));
            assert_eq!(document.revision, 2);
            assert!(document.macros().loaded().unwrap().get(7).is_empty());
            assert_eq!(document.undo(cx), None);
            // An edit that changes nothing is not written.
            document.edit(7, Edit::Clear, cx);
            assert_eq!(document.revision, 2);
        });
    }

    #[gpui_kit::test]
    fn results_from_an_earlier_connection_are_ignored(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::AddTap(a()), cx);
            document.connection = Some(ConnectionId::for_test(2));
            document.finish_write(connection(), 1, Vec::new(), Ok(()), cx);
            assert_eq!(document.written, 0);
        });
    }

    #[gpui_kit::test]
    fn a_keyboard_unplugged_during_a_write_is_written_again(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::AddTap(a()), cx);
            assert_eq!(document.writing, Some(1));
            document.clear(cx);
            // Plugged in again: the shown macros are not known to be on the keyboard.
            document.connection = Some(ConnectionId::for_test(2));
            document.macros = Loadable::Idle;
            document.load(ConnectionId::for_test(2), cx);
            assert!(document.write_error().is_some());
            document.retry_write(cx);
            assert!(document.writing.is_some());
            document.finish_write(
                ConnectionId::for_test(2),
                document.revision,
                Vec::new(),
                Ok(()),
                cx,
            );
            assert!(document.unfinished.is_empty());
        });
    }

    #[gpui_kit::test]
    fn unplugging_forgets_the_macros(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::AddTap(a()), cx);
            document.clear(cx);
            assert!(document.macros().loaded().is_none());
            document.edit(0, Edit::AddTap(a()), cx);
            assert_eq!(document.revision, 1);
        });
    }
}
