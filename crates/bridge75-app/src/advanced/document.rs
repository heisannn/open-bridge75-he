//! The advanced keys of the connected keyboard as this app knows them.
//!
//! The keyboard can't report its advanced keys, so when it connects the app shows the ones it last
//! wrote to that keyboard ([`KeyboardStore`]), or forty empty slots if it never wrote any. Every
//! change is shown at once and all forty slots are written, as the keyboard only saves them
//! together. Changes made while a write is in flight are written together once it ends, so a
//! quick series of changes does not queue one flash write each. The advanced keys are stored once
//! the keyboard has taken them.

use bridge75_core::advanced::AdvancedKey;
use bridge75_core::profile::AdvancedSlot;
use gpui_kit::{Context, Entity, SharedString, Subscription, Task};

use super::slots::{AdvancedSlots, Edit, SLOTS};
use crate::document::Loadable;
use crate::session::{ConnectionId, RequestError, Session, SessionEvent, SessionState};
use crate::store::{KeyboardStore, keyboard_id};

/// The advanced keys of one connected keyboard.
pub struct LoadedAdvanced {
    /// Names the keyboard's file in the store.
    keyboard: String,
    slots: AdvancedSlots,
    /// Whether the advanced keys came from the store, rather than being empty because this app
    /// never wrote any.
    stored: bool,
}

impl LoadedAdvanced {
    fn new(keyboard: String, stored: Option<Vec<AdvancedSlot>>) -> Self {
        LoadedAdvanced {
            keyboard,
            slots: stored
                .as_deref()
                .map(AdvancedSlots::from_profile)
                .unwrap_or_default(),
            stored: stored.is_some(),
        }
    }

    pub fn get(&self, slot: usize) -> Option<&AdvancedKey> {
        self.slots.get(slot)
    }

    /// Whether this app wrote advanced keys to the keyboard before, so the ones shown are what the
    /// keyboard has unless another tool changed them since.
    pub fn is_stored(&self) -> bool {
        self.stored
    }

    pub fn has_keys(&self) -> bool {
        self.slots.has_keys()
    }
}

pub struct AdvancedDocument {
    session: Entity<Session>,
    store: KeyboardStore,
    /// The connection the advanced keys belong to.
    connection: Option<ConnectionId>,
    keys: Loadable<LoadedAdvanced>,
    /// Counts every change, so a finished write can tell whether newer changes are waiting.
    revision: u64,
    /// The newest revision the keyboard has taken.
    written: u64,
    /// The revision being written, while a write is in flight.
    writing: Option<u64>,
    write_error: Option<SharedString>,
    save_error: Option<SharedString>,
    _write: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl AdvancedDocument {
    pub fn new(session: Entity<Session>, store: KeyboardStore, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&session, |this, _, event, cx| match event {
            SessionEvent::Connected(connection) => this.load(*connection, cx),
            SessionEvent::Disconnected => this.clear(cx),
            SessionEvent::Travel(_) | SessionEvent::Calibration(_) => {}
        });
        let mut document = AdvancedDocument {
            session: session.clone(),
            store,
            connection: None,
            keys: Loadable::Idle,
            revision: 0,
            written: 0,
            writing: None,
            write_error: None,
            save_error: None,
            _write: None,
            _subscriptions: vec![subscription],
        };
        if let Some(connection) = session.read(cx).connection() {
            document.load(connection, cx);
        }
        document
    }

    pub fn keys(&self) -> &Loadable<LoadedAdvanced> {
        &self.keys
    }

    /// Why the latest write failed. Cleared once a write succeeds.
    pub fn write_error(&self) -> Option<&SharedString> {
        self.write_error.as_ref()
    }

    /// Why the advanced keys the keyboard took couldn't be stored on this computer.
    pub fn save_error(&self) -> Option<&SharedString> {
        self.save_error.as_ref()
    }

    pub fn has_undo_history(&self) -> bool {
        self.keys
            .loaded()
            .is_some_and(|keys| keys.slots.has_undo_history())
    }

    /// Reads the stored advanced keys again for the current connection.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(connection) = self.session.read(cx).connection() {
            self.load(connection, cx);
        }
    }

    /// Shows the advanced keys stored for the keyboard of `connection`. Nothing is read from the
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
        self.keys = match self.store.load(&keyboard) {
            Ok(profile) => Loadable::Loaded(LoadedAdvanced::new(
                keyboard,
                profile.and_then(|p| p.advanced),
            )),
            Err(e) => Loadable::Failed(e.to_string().into()),
        };
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.connection = None;
        self.keys = Loadable::Idle;
        self.writing = None;
        self.write_error = None;
        self.save_error = None;
        self._write = None;
        cx.notify();
    }

    /// Applies `edit` to `slot` and writes the advanced keys.
    pub fn edit(&mut self, slot: usize, edit: Edit, cx: &mut Context<Self>) {
        let Some(keys) = self.keys.loaded_mut() else {
            return;
        };
        if keys.slots.apply(slot, edit) {
            self.changed(cx);
        }
    }

    /// Puts back what the newest change replaced and writes the advanced keys. Returns the slot it
    /// changed back.
    pub fn undo(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let slot = self.keys.loaded_mut()?.slots.undo()?;
        self.changed(cx);
        Some(slot)
    }

    /// Writes the advanced keys again after a failed write.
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

    /// Starts writing the current advanced keys, unless a write is in flight; that one starts the
    /// next write when it ends.
    fn write(&mut self, cx: &mut Context<Self>) {
        let (Some(connection), Some(keys)) = (self.connection, self.keys.loaded()) else {
            return;
        };
        if self.writing.is_some() || self.written == self.revision {
            return;
        }
        let revision = self.revision;
        let profile = keys.slots.profile();
        let slots: [Option<AdvancedKey>; SLOTS] = keys.slots.build();
        self.writing = Some(revision);
        let write = self.session.update(cx, |session, cx| {
            session.run(move |device| device.write_advanced_keys(&slots), cx)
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
        profile: Vec<AdvancedSlot>,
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
                if let Some(keys) = self.keys.loaded_mut() {
                    keys.stored = true;
                    self.save_error = self
                        .store
                        .update(&keys.keyboard, |p| p.advanced = Some(profile))
                        .err()
                        .map(|e| e.to_string().into());
                }
                // Changes made during the write.
                self.write(cx);
            }
            // Part of the slots may have reached the keyboard, but it saves them only when the
            // last one arrives, so it goes back to the previous ones once it restarts.
            Err(e) => self.write_error = Some(e.to_string().into()),
        }
        cx.notify();
    }
}

#[cfg(test)]
impl AdvancedDocument {
    /// A document whose advanced keys were loaded from connection 1 of a session with no keyboard
    /// behind it, so nothing a test does can reach a real keyboard.
    pub fn for_test(
        stored: Option<Vec<AdvancedSlot>>,
        store: KeyboardStore,
        cx: &mut Context<Self>,
    ) -> Self {
        use gpui_kit::AppContext as _;

        let session = cx.new(|_| Session::detached());
        let mut document = AdvancedDocument::new(session, store, cx);
        document.connection = Some(ConnectionId::for_test(1));
        document.keys = Loadable::Loaded(LoadedAdvanced::new(keyboard_id(None), stored));
        document
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::super::slots::Kind;
    use super::*;

    fn connection() -> ConnectionId {
        ConnectionId::for_test(1)
    }

    fn loaded(cx: &mut TestAppContext) -> Entity<AdvancedDocument> {
        cx.new(|cx| AdvancedDocument::for_test(None, KeyboardStore::none(), cx))
    }

    #[gpui_kit::test]
    fn changes_during_a_write_are_written_together_afterwards(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::Kind(Kind::ModTap), cx);
            assert_eq!(document.writing, Some(1));
            document.edit(1, Edit::Kind(Kind::Toggle), cx);
            document.edit(2, Edit::Kind(Kind::Dks), cx);
            assert_eq!(document.writing, Some(1));

            document.finish_write(connection(), 1, Vec::new(), Ok(()), cx);
            assert_eq!(document.written, 1);
            assert_eq!(document.writing, Some(3));
            assert!(document.keys().loaded().unwrap().is_stored());
        });
    }

    #[gpui_kit::test]
    fn a_failed_write_keeps_the_keys_and_can_be_retried(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::Kind(Kind::Toggle), cx);
            let error = RequestError::Device(bridge75_device::Error::Timeout("write".into()));
            document.finish_write(connection(), 1, Vec::new(), Err(error), cx);
            assert!(document.write_error().is_some());
            assert!(document.keys().loaded().unwrap().get(0).is_some());
            assert!(!document.keys().loaded().unwrap().is_stored());

            document.retry_write(cx);
            assert!(document.write_error().is_none());
            assert_eq!(document.writing, Some(1));
        });
    }

    #[gpui_kit::test]
    fn undo_writes_the_previous_slot(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(7, Edit::Kind(Kind::Toggle), cx);
            assert_eq!(document.undo(cx), Some(7));
            assert_eq!(document.revision, 2);
            assert!(document.keys().loaded().unwrap().get(7).is_none());
            assert_eq!(document.undo(cx), None);
            // An edit that changes nothing is not written.
            document.edit(7, Edit::Kind(Kind::Empty), cx);
            assert_eq!(document.revision, 2);
        });
    }

    #[gpui_kit::test]
    fn results_from_an_earlier_connection_are_ignored(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::Kind(Kind::Toggle), cx);
            document.connection = Some(ConnectionId::for_test(2));
            document.finish_write(connection(), 1, Vec::new(), Ok(()), cx);
            assert_eq!(document.written, 0);
        });
    }

    #[gpui_kit::test]
    fn unplugging_forgets_the_keys(cx: &mut TestAppContext) {
        let document = loaded(cx);
        document.update(cx, |document, cx| {
            document.edit(0, Edit::Kind(Kind::Toggle), cx);
            document.clear(cx);
            assert!(document.keys().loaded().is_none());
            document.edit(0, Edit::Kind(Kind::Toggle), cx);
            assert_eq!(document.revision, 1);
        });
    }
}
