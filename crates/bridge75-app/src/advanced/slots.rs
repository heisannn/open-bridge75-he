//! The forty advanced keys as the app knows them, and the changes that can be undone. No GPUI.

use std::collections::VecDeque;

use bridge75_core::advanced::{
    AdvancedKey, DKS_BINDINGS, Dks, DksAction, DksBinding, MAX_HOLD_MS, MIN_HOLD_MS, ModTap, Toggle,
};
use bridge75_core::he::Travel;
use bridge75_core::keymap::{ADVANCED_SLOTS, KeyAction};
use bridge75_core::profile::AdvancedSlot;

use crate::document::MIN_TRAVEL;

/// How many changes are kept for undo. Older ones are forgotten.
const UNDO_LIMIT: usize = 100;

/// Number of slots.
pub const SLOTS: usize = ADVANCED_SLOTS as usize;

/// The hold time a new Mod-Tap starts with (ms).
const DEFAULT_HOLD_TIME: u16 = 200;

/// The points a new DKS starts with: 1.0 and 3.4 mm on the way down, 3.0 and 0.5 mm back up.
const DEFAULT_POINTS: [Travel; 4] = [
    Travel::from_raw(10),
    Travel::from_raw(34),
    Travel::from_raw(30),
    Travel::from_raw(5),
];

/// What a key does in each stage once a DKS row gets it: as if it were pressed normally.
const DEFAULT_STAGES: [DksAction; 4] = [
    DksAction::Hold,
    DksAction::Hold,
    DksAction::Hold,
    DksAction::Release,
];

/// A DKS row without a key.
const NO_BINDING: DksBinding = DksBinding {
    key: KeyAction::None,
    stages: [DksAction::Release; 4],
};

/// `ms` as the keyboard counts a hold: the nearest 10 ms, from [`MIN_HOLD_MS`] to [`MAX_HOLD_MS`].
pub fn hold_time_from_ms(ms: u64) -> u16 {
    let rounded = (ms + 5) / 10 * 10;
    rounded.clamp(u64::from(MIN_HOLD_MS), u64::from(MAX_HOLD_MS)) as u16
}

/// What a slot is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Empty,
    ModTap,
    Toggle,
    Dks,
}

impl Kind {
    pub fn of(key: Option<&AdvancedKey>) -> Self {
        match key {
            None => Kind::Empty,
            Some(AdvancedKey::ModTap(_)) => Kind::ModTap,
            Some(AdvancedKey::Toggle(_)) => Kind::Toggle,
            Some(AdvancedKey::Dks(_)) => Kind::Dks,
        }
    }
}

/// The key a slot mainly sends, which it keeps when it becomes another kind.
fn main_key(key: Option<&AdvancedKey>) -> KeyAction {
    match key {
        None => KeyAction::None,
        Some(AdvancedKey::ModTap(mt)) => mt.tap,
        Some(AdvancedKey::Toggle(toggle)) => toggle.key,
        Some(AdvancedKey::Dks(dks)) => dks
            .bindings
            .iter()
            .map(|binding| binding.key)
            .find(|key| *key != KeyAction::None)
            .unwrap_or(KeyAction::None),
    }
}

/// A DKS row with `key` in it, or an empty one.
fn binding(key: KeyAction) -> DksBinding {
    if key == KeyAction::None {
        NO_BINDING
    } else {
        DksBinding {
            key,
            stages: DEFAULT_STAGES,
        }
    }
}

/// Gives a DKS one row for each key it can have, so a row keeps its place when another empties.
fn with_all_rows(mut key: AdvancedKey) -> AdvancedKey {
    if let AdvancedKey::Dks(dks) = &mut key {
        dks.bindings.resize(DKS_BINDINGS, NO_BINDING);
    }
    key
}

/// `key` as it is written and stored: only the DKS rows that have a key.
fn without_empty_rows(key: &AdvancedKey) -> AdvancedKey {
    let mut key = key.clone();
    if let AdvancedKey::Dks(dks) = &mut key {
        dks.bindings
            .retain(|binding| binding.key != KeyAction::None);
    }
    key
}

/// `points` with the point of stage `ix` at `travel`. In each direction, the shallower point stays
/// shallower than the deeper one: if `travel` passes the other point, that point moves along.
fn move_point(mut points: [Travel; 4], ix: usize, travel: Travel) -> [Travel; 4] {
    // The shallower and the deeper point of the same direction.
    let (shallow, deep) = if ix < 2 { (0, 1) } else { (3, 2) };
    if ix == shallow {
        let moved = travel.raw().clamp(MIN_TRAVEL.raw(), Travel::MAX.raw() - 1);
        points[shallow] = Travel::from_raw(moved);
        if points[deep].raw() <= moved {
            points[deep] = Travel::from_raw(moved + 1);
        }
    } else {
        let moved = travel.raw().clamp(MIN_TRAVEL.raw() + 1, Travel::MAX.raw());
        points[deep] = Travel::from_raw(moved);
        if points[shallow].raw() >= moved {
            points[shallow] = Travel::from_raw(moved - 1);
        }
    }
    points
}

/// A change to one slot. A change that does not fit what the slot is changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Kind(Kind),
    Hold(KeyAction),
    Tap(KeyAction),
    /// In ms, a multiple of 10 from [`MIN_HOLD_MS`] to [`MAX_HOLD_MS`].
    HoldTime(u16),
    ToggleKey(KeyAction),
    /// The point of a DKS stage.
    Point(usize, Travel),
    /// The key of a DKS row.
    RowKey(usize, KeyAction),
    /// What the key of a DKS row does in a stage.
    Stage {
        row: usize,
        stage: usize,
        action: DksAction,
    },
}

/// One change, as the slot it replaced.
#[derive(Clone, Debug)]
struct Change {
    slot: usize,
    previous: Option<AdvancedKey>,
}

/// All forty slots. A DKS has a row for each key it can have, including those without a key.
#[derive(Clone, Debug)]
pub struct AdvancedSlots {
    slots: [Option<AdvancedKey>; SLOTS],
    undo: VecDeque<Change>,
}

impl Default for AdvancedSlots {
    fn default() -> Self {
        AdvancedSlots::from_profile(&[])
    }
}

impl AdvancedSlots {
    /// Takes the advanced keys of a stored profile. Slots it lacks are empty.
    pub fn from_profile(stored: &[AdvancedSlot]) -> Self {
        let mut slots: [Option<AdvancedKey>; SLOTS] = std::array::from_fn(|_| None);
        for entry in stored {
            // A profile that names a slot beyond the last fails to load, so this never skips.
            if let Some(slot) = slots.get_mut(entry.slot as usize) {
                *slot = Some(with_all_rows(entry.key.clone()));
            }
        }
        AdvancedSlots {
            slots,
            undo: VecDeque::new(),
        }
    }

    pub fn get(&self, slot: usize) -> Option<&AdvancedKey> {
        self.slots.get(slot)?.as_ref()
    }

    /// Whether any slot is in use.
    pub fn has_keys(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    /// The slots in use, as a profile stores them.
    pub fn profile(&self) -> Vec<AdvancedSlot> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, key)| {
                Some(AdvancedSlot {
                    slot: slot as u8,
                    key: without_empty_rows(key.as_ref()?),
                })
            })
            .collect()
    }

    /// All forty slots as they are written.
    pub fn build(&self) -> [Option<AdvancedKey>; SLOTS] {
        std::array::from_fn(|slot| self.slots[slot].as_ref().map(without_empty_rows))
    }

    pub fn has_undo_history(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Applies `edit` to `slot`. Returns whether it changed anything; only then can it be undone.
    pub fn apply(&mut self, slot: usize, edit: Edit) -> bool {
        let Some(previous) = self.slots.get(slot).cloned() else {
            return false;
        };
        let next = Self::edited(previous.clone(), edit);
        if next == previous {
            return false;
        }
        self.slots[slot] = next;
        if self.undo.len() == UNDO_LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back(Change { slot, previous });
        true
    }

    fn edited(key: Option<AdvancedKey>, edit: Edit) -> Option<AdvancedKey> {
        if let Edit::Kind(kind) = edit {
            return Self::with_kind(key, kind);
        }
        let mut key = key?;
        match (&mut key, edit) {
            (AdvancedKey::ModTap(mt), Edit::Hold(action)) => mt.hold = action,
            (AdvancedKey::ModTap(mt), Edit::Tap(action)) => mt.tap = action,
            (AdvancedKey::ModTap(mt), Edit::HoldTime(ms)) => mt.hold_time = ms,
            (AdvancedKey::Toggle(toggle), Edit::ToggleKey(action)) => toggle.key = action,
            (AdvancedKey::Dks(dks), Edit::Point(ix, travel)) if ix < dks.points.len() => {
                dks.points = move_point(dks.points, ix, travel);
            }
            (AdvancedKey::Dks(dks), Edit::RowKey(row, action)) => {
                if let Some(row) = dks.bindings.get_mut(row) {
                    // A key that replaces another does what that one did.
                    if row.key == KeyAction::None || action == KeyAction::None {
                        *row = binding(action);
                    } else {
                        row.key = action;
                    }
                }
            }
            (AdvancedKey::Dks(dks), Edit::Stage { row, stage, action }) => {
                if let Some(entry) = dks
                    .bindings
                    .get_mut(row)
                    .filter(|row| row.key != KeyAction::None)
                    .and_then(|row| row.stages.get_mut(stage))
                {
                    *entry = action;
                }
            }
            _ => {}
        }
        Some(key)
    }

    fn with_kind(key: Option<AdvancedKey>, kind: Kind) -> Option<AdvancedKey> {
        if Kind::of(key.as_ref()) == kind {
            return key;
        }
        let main = main_key(key.as_ref());
        match kind {
            Kind::Empty => None,
            Kind::ModTap => Some(AdvancedKey::ModTap(ModTap {
                hold: KeyAction::None,
                tap: main,
                hold_time: DEFAULT_HOLD_TIME,
            })),
            Kind::Toggle => Some(AdvancedKey::Toggle(Toggle { key: main })),
            Kind::Dks => Some(with_all_rows(AdvancedKey::Dks(Dks {
                points: DEFAULT_POINTS,
                bindings: vec![binding(main)],
            }))),
        }
    }

    /// Puts back what the newest change replaced. Returns the slot it changed.
    pub fn undo(&mut self) -> Option<usize> {
        let change = self.undo.pop_back()?;
        self.slots[change.slot] = change.previous;
        Some(change.slot)
    }
}

#[cfg(test)]
mod tests {
    use bridge75_core::profile::Profile;

    use super::*;

    fn key(name: &str) -> KeyAction {
        name.parse().unwrap()
    }

    fn travel(raw: u8) -> Travel {
        Travel::from_raw(raw)
    }

    fn mod_tap(slots: &AdvancedSlots, slot: usize) -> ModTap {
        match slots.get(slot) {
            Some(AdvancedKey::ModTap(mt)) => *mt,
            other => panic!("{other:?}"),
        }
    }

    fn dks(slots: &AdvancedSlots, slot: usize) -> Dks {
        match slots.get(slot) {
            Some(AdvancedKey::Dks(dks)) => dks.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hold_times_follow_the_keyboard_steps() {
        assert_eq!(hold_time_from_ms(0), MIN_HOLD_MS);
        assert_eq!(hold_time_from_ms(204), 200);
        assert_eq!(hold_time_from_ms(205), 210);
        assert_eq!(hold_time_from_ms(100_000), MAX_HOLD_MS);
    }

    #[test]
    fn a_mod_tap_is_valid_as_soon_as_it_is_chosen() {
        let mut slots = AdvancedSlots::default();
        assert!(slots.apply(3, Edit::Kind(Kind::ModTap)));
        assert!(slots.apply(3, Edit::Tap(key("esc"))));
        assert!(slots.apply(3, Edit::Hold(key("lctrl"))));
        assert!(slots.apply(3, Edit::HoldTime(150)));
        let written = slots.build();
        let mt = written[3].as_ref().unwrap();
        assert_eq!(
            &mt.encode().unwrap()[..10],
            &[2, 0, 0xE0, 0, 0, 0, 0x29, 0, 0, 15]
        );
        assert!(written[0].is_none());
    }

    #[test]
    fn a_new_slot_of_each_kind_can_be_written() {
        for kind in [Kind::ModTap, Kind::Toggle, Kind::Dks] {
            let mut slots = AdvancedSlots::default();
            assert!(slots.apply(0, Edit::Kind(kind)));
            assert!(
                slots.build()[0].as_ref().unwrap().encode().is_ok(),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn edits_that_do_not_fit_the_slot_change_nothing() {
        let mut slots = AdvancedSlots::default();
        assert!(!slots.apply(0, Edit::Tap(key("a"))));
        assert!(!slots.apply(0, Edit::Kind(Kind::Empty)));
        assert!(!slots.apply(SLOTS, Edit::Kind(Kind::Toggle)));
        slots.apply(0, Edit::Kind(Kind::Toggle));
        assert!(!slots.apply(0, Edit::Hold(key("a"))));
        assert!(!slots.apply(0, Edit::Kind(Kind::Toggle)));
        assert!(!slots.apply(0, Edit::Point(0, travel(5))));
    }

    #[test]
    fn a_slot_keeps_its_main_key_when_it_changes_kind() {
        let mut slots = AdvancedSlots::default();
        slots.apply(0, Edit::Kind(Kind::Toggle));
        slots.apply(0, Edit::ToggleKey(key("a")));
        slots.apply(0, Edit::Kind(Kind::ModTap));
        assert_eq!(mod_tap(&slots, 0).tap, key("a"));
        slots.apply(0, Edit::Kind(Kind::Dks));
        let row = dks(&slots, 0).bindings[0];
        assert_eq!((row.key, row.stages), (key("a"), DEFAULT_STAGES));
        slots.apply(0, Edit::RowKey(0, KeyAction::None));
        slots.apply(0, Edit::RowKey(2, key("b")));
        slots.apply(0, Edit::Kind(Kind::Toggle));
        assert_eq!(
            slots.get(0),
            Some(&AdvancedKey::Toggle(Toggle { key: key("b") }))
        );
    }

    #[test]
    fn dks_rows_keep_their_place_and_only_keys_are_written() {
        let mut slots = AdvancedSlots::default();
        slots.apply(5, Edit::Kind(Kind::Dks));
        assert_eq!(dks(&slots, 5).bindings.len(), DKS_BINDINGS);
        assert!(slots.apply(5, Edit::RowKey(2, key("a"))));
        let tap = Edit::Stage {
            row: 2,
            stage: 1,
            action: DksAction::Tap,
        };
        assert!(slots.apply(5, tap));
        // A row without a key has no stages to change.
        assert!(!slots.apply(
            5,
            Edit::Stage {
                row: 0,
                stage: 0,
                action: DksAction::Tap
            }
        ));
        // A key that replaces another does what that one did.
        assert!(slots.apply(5, Edit::RowKey(2, key("b"))));
        assert_eq!(dks(&slots, 5).bindings[2].stages[1], DksAction::Tap);

        let profile = slots.profile();
        match &profile[0].key {
            AdvancedKey::Dks(dks) => {
                assert_eq!(dks.bindings.len(), 1);
                assert_eq!(dks.bindings[0].key, key("b"));
            }
            other => panic!("{other:?}"),
        }
        // An emptied row starts over.
        assert!(slots.apply(5, Edit::RowKey(2, KeyAction::None)));
        assert_eq!(dks(&slots, 5).bindings[2], NO_BINDING);
    }

    #[test]
    fn points_stay_in_order_within_each_direction() {
        let points = |raw: [u8; 4]| raw.map(travel);
        let start = points([10, 34, 30, 5]);
        // Down: stage 1 is shallower than stage 2.
        assert_eq!(move_point(start, 0, travel(20)), points([20, 34, 30, 5]));
        assert_eq!(move_point(start, 0, travel(34)), points([34, 35, 30, 5]));
        assert_eq!(move_point(start, 1, travel(10)), points([9, 10, 30, 5]));
        // Back up: stage 4 is shallower than stage 3.
        assert_eq!(move_point(start, 2, travel(5)), points([10, 34, 5, 4]));
        assert_eq!(move_point(start, 3, travel(30)), points([10, 34, 31, 30]));
        // Each stays within what the keyboard can sense.
        assert_eq!(move_point(start, 0, travel(36)), points([35, 36, 30, 5]));
        assert_eq!(move_point(start, 1, travel(0)), points([1, 2, 30, 5]));
        assert_eq!(move_point(start, 3, travel(0)), points([10, 34, 30, 1]));
        assert_eq!(move_point(start, 2, travel(36)), points([10, 34, 36, 5]));
    }

    #[test]
    fn undo_puts_back_changes_newest_first() {
        let mut slots = AdvancedSlots::default();
        slots.apply(2, Edit::Kind(Kind::ModTap));
        slots.apply(7, Edit::Kind(Kind::Dks));
        slots.apply(2, Edit::Kind(Kind::Empty));
        assert_eq!(slots.undo(), Some(2));
        assert!(slots.get(2).is_some());
        assert_eq!(slots.undo(), Some(7));
        assert!(slots.get(7).is_none());
        assert_eq!(slots.undo(), Some(2));
        assert!(!slots.has_keys());
        assert!(!slots.has_undo_history());
        assert_eq!(slots.undo(), None);
    }

    #[test]
    fn what_is_stored_loads_again_from_a_profile_file() {
        let mut slots = AdvancedSlots::default();
        slots.apply(1, Edit::Kind(Kind::ModTap));
        slots.apply(1, Edit::Tap(key("esc")));
        slots.apply(1, Edit::Hold(key("lctrl")));
        slots.apply(2, Edit::Kind(Kind::Toggle));
        slots.apply(2, Edit::ToggleKey(key("lshift")));
        slots.apply(39, Edit::Kind(Kind::Dks));
        slots.apply(39, Edit::RowKey(1, key("a")));

        let profile = Profile {
            advanced: Some(slots.profile()),
            ..Profile::default()
        };
        let loaded = Profile::from_toml(&profile.to_toml()).unwrap();
        let again = AdvancedSlots::from_profile(&loaded.advanced.unwrap());
        for slot in 0..39 {
            assert_eq!(again.get(slot), slots.get(slot), "{slot}");
        }
        // The empty DKS row before the key is not kept, so the key moves up.
        assert_eq!(dks(&again, 39).bindings[0].key, key("a"));
        assert!(!again.has_undo_history());
    }

    #[test]
    fn no_advanced_keys_are_told_apart_from_none_written() {
        let profile = Profile {
            advanced: Some(AdvancedSlots::default().profile()),
            ..Profile::default()
        };
        let loaded = Profile::from_toml(&profile.to_toml()).unwrap();
        assert_eq!(loaded.advanced, Some(Vec::new()));
    }
}
