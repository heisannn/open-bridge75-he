//! The ten macros as the app knows them, and the changes that can be undone. No GPUI.
//!
//! Each event gets an [`EventId`] that stays with it while events are added, moved and removed,
//! so the page can keep a row's controls with its event. The ids are not stored.

use std::collections::VecDeque;

use bridge75_core::keymap::MACRO_SLOTS;
use bridge75_core::macros::{
    MAX_EVENTS, MIN_DELAY_MS, Macro, MacroAction, MacroEvent, MacroTarget, RepeatMode,
};
use bridge75_core::profile::MacroSlot;

/// How many changes are kept for undo. Older ones are forgotten.
const UNDO_LIMIT: usize = 100;

/// Number of slots.
pub const SLOTS: usize = MACRO_SLOTS as usize;

/// The delay an added event starts with (ms).
pub const DEFAULT_DELAY: u16 = 20;

/// The longest delay, the largest multiple of the keyboard's step that fits (ms).
pub const MAX_DELAY: u16 = u16::MAX - u16::MAX % MIN_DELAY_MS;

/// The largest repeat count.
pub const MAX_COUNT: u16 = u16::MAX;

/// `ms` as the keyboard counts it: the nearest multiple of [`MIN_DELAY_MS`], from
/// [`MIN_DELAY_MS`] to [`MAX_DELAY`].
pub fn delay_from_ms(ms: u64) -> u16 {
    let step = u64::from(MIN_DELAY_MS);
    let rounded = (ms + step / 2) / step * step;
    rounded.clamp(step, u64::from(MAX_DELAY)) as u16
}

/// Identifies an event while the app runs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct EventId(u64);

impl EventId {
    /// A number for element ids.
    pub fn ix(self) -> usize {
        self.0 as usize
    }
}

/// One macro: how it repeats and its events, each with its id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroDraft {
    pub repeat: RepeatMode,
    /// How many times it runs when `repeat` is [`RepeatMode::Count`]. At least 1.
    pub count: u16,
    pub events: Vec<(EventId, MacroEvent)>,
}

impl MacroDraft {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The macro as it is written and stored.
    pub fn to_macro(&self) -> Macro {
        Macro {
            repeat: self.repeat,
            count: self.count,
            events: self.events.iter().map(|(_, e)| *e).collect(),
        }
    }

    fn position(&self, id: EventId) -> Option<usize> {
        self.events.iter().position(|(i, _)| *i == id)
    }

    pub fn event(&self, id: EventId) -> Option<&MacroEvent> {
        self.events.iter().find(|(i, _)| *i == id).map(|(_, e)| e)
    }
}

/// Whether `event` presses its target.
pub fn is_press(event: &MacroEvent) -> bool {
    matches!(event.action, MacroAction::Press(_))
}

pub fn target(event: &MacroEvent) -> MacroTarget {
    match event.action {
        MacroAction::Press(t) | MacroAction::Release(t) => t,
    }
}

/// One change, as the macro it replaced.
#[derive(Clone, Debug)]
struct Change {
    slot: usize,
    previous: MacroDraft,
}

/// A change to one macro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Repeat(RepeatMode),
    Count(u16),
    /// Adds a press and a release of the target at the end.
    AddTap(MacroTarget),
    /// Makes the event press (`true`) or release its target.
    Press(EventId, bool),
    Target(EventId, MacroTarget),
    Delay(EventId, u16),
    /// Moves the event one place towards the start (`true`) or the end.
    Move(EventId, bool),
    Remove(EventId),
    /// Removes every event.
    Clear,
}

/// All ten macros.
#[derive(Clone, Debug)]
pub struct MacroSlots {
    slots: [MacroDraft; SLOTS],
    next_id: u64,
    undo: VecDeque<Change>,
}

impl Default for MacroSlots {
    fn default() -> Self {
        MacroSlots::from_profile(&[])
    }
}

impl MacroSlots {
    /// Takes the macros of a stored profile. Slots it lacks are empty.
    pub fn from_profile(stored: &[MacroSlot]) -> Self {
        let mut slots = MacroSlots {
            slots: std::array::from_fn(|_| MacroDraft {
                count: 1,
                ..MacroDraft::default()
            }),
            next_id: 0,
            undo: VecDeque::new(),
        };
        for entry in stored {
            // A profile that names a slot beyond the last fails to load, so this never skips.
            if entry.slot as usize >= SLOTS {
                continue;
            }
            let m = &entry.r#macro;
            let events = m.events.iter().map(|e| (slots.new_id(), *e)).collect();
            slots.slots[entry.slot as usize] = MacroDraft {
                repeat: m.repeat,
                count: m.count.max(1),
                events,
            };
        }
        slots
    }

    fn new_id(&mut self) -> EventId {
        self.next_id += 1;
        EventId(self.next_id)
    }

    pub fn get(&self, slot: usize) -> &MacroDraft {
        &self.slots[slot]
    }

    /// Whether any macro has events.
    pub fn has_events(&self) -> bool {
        self.slots.iter().any(|m| !m.is_empty())
    }

    /// The macros with events, as a profile stores them.
    pub fn profile(&self) -> Vec<MacroSlot> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.is_empty())
            .map(|(slot, m)| MacroSlot {
                slot: slot as u8,
                r#macro: m.to_macro(),
            })
            .collect()
    }

    /// All ten slots as they are written. An empty macro is written as an empty slot, so a key
    /// that runs it sends its fallback key.
    pub fn build(&self) -> [Option<Macro>; SLOTS] {
        std::array::from_fn(|slot| {
            let m = &self.slots[slot];
            (!m.is_empty()).then(|| m.to_macro())
        })
    }

    pub fn has_undo_history(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Applies `edit` to the macro in `slot`. Returns whether it changed anything; only then
    /// can it be undone.
    pub fn apply(&mut self, slot: usize, edit: Edit) -> bool {
        let Some(previous) = self.slots.get(slot).cloned() else {
            return false;
        };
        let mut next = previous.clone();
        match edit {
            Edit::Repeat(repeat) => next.repeat = repeat,
            Edit::Count(count) => next.count = count.max(1),
            Edit::AddTap(target) => {
                if next.events.len() + 2 > MAX_EVENTS {
                    return false;
                }
                for action in [MacroAction::Press(target), MacroAction::Release(target)] {
                    let id = self.new_id();
                    next.events.push((
                        id,
                        MacroEvent {
                            action,
                            delay: DEFAULT_DELAY,
                        },
                    ));
                }
            }
            Edit::Press(id, press) => {
                let Some(ix) = next.position(id) else {
                    return false;
                };
                let event = &mut next.events[ix].1;
                let target = target(event);
                event.action = if press {
                    MacroAction::Press(target)
                } else {
                    MacroAction::Release(target)
                };
            }
            Edit::Target(id, target) => {
                let Some(ix) = next.position(id) else {
                    return false;
                };
                let event = &mut next.events[ix].1;
                event.action = match event.action {
                    MacroAction::Press(_) => MacroAction::Press(target),
                    MacroAction::Release(_) => MacroAction::Release(target),
                };
            }
            Edit::Delay(id, delay) => {
                let Some(ix) = next.position(id) else {
                    return false;
                };
                next.events[ix].1.delay = delay_from_ms(u64::from(delay));
            }
            Edit::Move(id, earlier) => {
                let Some(ix) = next.position(id) else {
                    return false;
                };
                let to = if earlier {
                    ix.checked_sub(1)
                } else {
                    Some(ix + 1).filter(|to| *to < next.events.len())
                };
                let Some(to) = to else {
                    return false;
                };
                next.events.swap(ix, to);
            }
            Edit::Remove(id) => {
                let Some(ix) = next.position(id) else {
                    return false;
                };
                next.events.remove(ix);
            }
            Edit::Clear => next.events.clear(),
        }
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

    /// Puts back what the newest change replaced. Returns the slot it changed.
    pub fn undo(&mut self) -> Option<usize> {
        let change = self.undo.pop_back()?;
        self.slots[change.slot] = change.previous;
        Some(change.slot)
    }
}

#[cfg(test)]
mod tests {
    use bridge75_core::hid::Usage;

    use super::*;

    fn key(name: &str) -> MacroTarget {
        MacroTarget::Key(name.parse::<Usage>().unwrap())
    }

    fn ids(slots: &MacroSlots, slot: usize) -> Vec<EventId> {
        slots.get(slot).events.iter().map(|(id, _)| *id).collect()
    }

    #[test]
    fn delays_follow_the_keyboard_steps() {
        assert_eq!(delay_from_ms(0), MIN_DELAY_MS);
        assert_eq!(delay_from_ms(21), 20);
        assert_eq!(delay_from_ms(22), 24);
        assert_eq!(delay_from_ms(100_000), MAX_DELAY);
        assert_eq!(MAX_DELAY % MIN_DELAY_MS, 0);
    }

    #[test]
    fn a_tap_adds_a_press_and_a_release() {
        let mut slots = MacroSlots::default();
        assert!(slots.apply(3, Edit::AddTap(key("a"))));
        let m = slots.get(3).to_macro();
        assert_eq!(
            m.events.iter().map(|e| e.action).collect::<Vec<_>>(),
            [MacroAction::Press(key("a")), MacroAction::Release(key("a"))]
        );
        assert!(m.validate().is_ok());
        assert!(slots.build()[3].is_some());
        assert!(slots.build()[0].is_none());
    }

    #[test]
    fn a_macro_holds_at_most_max_events() {
        let mut slots = MacroSlots::default();
        for _ in 0..MAX_EVENTS / 2 {
            assert!(slots.apply(0, Edit::AddTap(key("a"))));
        }
        assert!(!slots.apply(0, Edit::AddTap(key("a"))));
        assert_eq!(slots.get(0).events.len(), MAX_EVENTS);
        assert!(slots.get(0).to_macro().validate().is_ok());
    }

    #[test]
    fn events_keep_their_ids_when_moved_and_removed() {
        let mut slots = MacroSlots::default();
        slots.apply(0, Edit::AddTap(key("a")));
        slots.apply(0, Edit::AddTap(key("b")));
        let before = ids(&slots, 0);
        assert!(slots.apply(0, Edit::Move(before[2], true)));
        assert_eq!(ids(&slots, 0), [before[0], before[2], before[1], before[3]]);
        // The first can't move earlier, the last can't move later.
        assert!(!slots.apply(0, Edit::Move(before[0], true)));
        assert!(!slots.apply(0, Edit::Move(before[3], false)));
        assert!(slots.apply(0, Edit::Remove(before[2])));
        assert_eq!(ids(&slots, 0), [before[0], before[1], before[3]]);
    }

    #[test]
    fn events_change_action_target_and_delay() {
        let mut slots = MacroSlots::default();
        slots.apply(1, Edit::AddTap(key("a")));
        let id = ids(&slots, 1)[1];
        assert!(slots.apply(1, Edit::Press(id, true)));
        assert!(slots.apply(1, Edit::Target(id, MacroTarget::Mouse(1))));
        assert!(slots.apply(1, Edit::Delay(id, 101)));
        let event = *slots.get(1).event(id).unwrap();
        assert_eq!(event.action, MacroAction::Press(MacroTarget::Mouse(1)));
        assert_eq!(event.delay, 100);
        // Setting what it already has is no change.
        assert!(!slots.apply(1, Edit::Delay(id, 100)));
        assert!(!slots.apply(1, Edit::Press(id, true)));
    }

    #[test]
    fn undo_puts_back_changes_newest_first() {
        let mut slots = MacroSlots::default();
        slots.apply(2, Edit::AddTap(key("a")));
        slots.apply(5, Edit::Repeat(RepeatMode::Hold));
        slots.apply(2, Edit::Clear);
        assert!(slots.get(2).is_empty());
        assert_eq!(slots.undo(), Some(2));
        assert_eq!(slots.get(2).events.len(), 2);
        assert_eq!(slots.undo(), Some(5));
        assert_eq!(slots.get(5).repeat, RepeatMode::Once);
        assert_eq!(slots.undo(), Some(2));
        assert!(slots.get(2).is_empty());
        assert!(!slots.has_undo_history());
        assert_eq!(slots.undo(), None);
    }

    #[test]
    fn the_profile_has_the_macros_with_events() {
        let mut slots = MacroSlots::default();
        slots.apply(4, Edit::AddTap(key("enter")));
        slots.apply(4, Edit::Repeat(RepeatMode::Count));
        slots.apply(4, Edit::Count(3));
        slots.apply(6, Edit::Repeat(RepeatMode::Toggle));
        let profile = slots.profile();
        assert_eq!(profile.len(), 1);
        assert_eq!(profile[0].slot, 4);
        assert_eq!(profile[0].r#macro.count, 3);

        let loaded = MacroSlots::from_profile(&profile);
        assert_eq!(loaded.get(4).to_macro(), slots.get(4).to_macro());
        assert!(loaded.get(6).is_empty());
        assert!(!loaded.has_undo_history());
    }
}
