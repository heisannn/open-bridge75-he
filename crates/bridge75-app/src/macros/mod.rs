//! Macros: up to ten sequences of key and mouse button presses and releases, each run by the
//! keys assigned to it on the keymap page.
//!
//! The slots are listed beside the editor of the selected one. Its events are written in the
//! order shown, each followed by its wait. A wait is written when its field is left or Enter is
//! pressed in it.

mod document;
mod slots;

use std::collections::BTreeMap;

use bridge75_core::keymap::{KeyAction, Layer, MouseButtons};
use bridge75_core::macros::{MAX_EVENTS, MIN_DELAY_MS, MacroEvent, MacroTarget, RepeatMode};
use gpui_kit::assets::IconName as AppIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Rems, Render,
    SharedString, Styled as _, Subscription, Window, actions, div, rems,
};
use rust_i18n::t;

use crate::document::Loadable;
use crate::keyboard;
use crate::keymap::KeymapDocument;
use crate::keymap::assignment::{key_sections, label, short_label};
use crate::number_field::{NumberField, NumberRange};
use crate::page::{self, Field, PageHeader};
use crate::session::Session;
use crate::store::KeyboardStore;
pub use document::MacroDocument;
use slots::{Edit, EventId, MAX_COUNT, MAX_DELAY, MacroDraft, SLOTS, is_press, target};

actions!(
    macros,
    [
        /// Undo the newest change of the macros.
        Undo,
    ]
);

/// Key context of the whole page.
const CONTEXT: &str = "MacroPage";

/// Width of the list of slots.
const SLOT_LIST_WIDTH: Rems = rems(11.);
/// Space between the list of slots and the editor.
const SLOT_GAP: Rems = rems(1.5);

/// Widths of the columns of the event list. A row fits the editor, which takes the width of
/// the board that the list of slots leaves; the test below keeps them in step.
const NUMBER_WIDTH: Rems = rems(2.);
const ACTION_WIDTH: Rems = rems(7.);
const TARGET_WIDTH: Rems = rems(10.5);
const DELAY_WIDTH: Rems = rems(8.5);
/// Width of a small icon button, as GPUI Component draws it.
const ICON_BUTTON_WIDTH: Rems = rems(1.5);
/// Space between the columns.
const COLUMN_GAP: Rems = rems(0.5);

/// Width of the repeat menu and of the count beside it.
const REPEAT_WIDTH: Rems = rems(14.);
const COUNT_WIDTH: Rems = rems(9.);

/// Mouse buttons a macro can press: left, right and middle.
const MOUSE_BUTTONS: [u8; 3] = [1, 2, 4];

/// The numbers the count and the waits take.
const COUNT_RANGE: NumberRange = NumberRange {
    min: 1.,
    max: MAX_COUNT as f64,
    step: 1.,
};
const DELAY_RANGE: NumberRange = NumberRange {
    min: MIN_DELAY_MS as f64,
    max: MAX_DELAY as f64,
    step: MIN_DELAY_MS as f64,
};

/// The repeat modes in the order of their menu.
const REPEATS: [RepeatMode; 4] = [
    RepeatMode::Once,
    RepeatMode::Count,
    RepeatMode::Toggle,
    RepeatMode::Hold,
];

/// Binds the page's keyboard shortcuts.
pub fn init(cx: &mut App) {
    let mac = cx.platform_info().is_mac();
    cx.bind_keys([KeyBinding::new(
        if mac { "cmd-z" } else { "ctrl-z" },
        Undo,
        Some(CONTEXT),
    )]);
}

/// Creates the macro document for `session`.
pub fn new(session: Entity<Session>, cx: &mut App) -> Entity<MacroDocument> {
    cx.new(|cx| MacroDocument::new(session, KeyboardStore::new(), cx))
}

fn editor_width() -> Rems {
    rems(keyboard::WIDTH.0 - SLOT_LIST_WIDTH.0 - SLOT_GAP.0)
}

fn slot_name(slot: usize) -> SharedString {
    t!("keymap.action.macro", slot = slot).into()
}

fn repeat_label(repeat: RepeatMode) -> SharedString {
    match repeat {
        RepeatMode::Once => t!("macros.repeat.once"),
        RepeatMode::Count => t!("macros.repeat.count"),
        RepeatMode::Toggle => t!("macros.repeat.toggle"),
        RepeatMode::Hold => t!("macros.repeat.hold"),
    }
    .into()
}

fn action_label(press: bool) -> SharedString {
    if press {
        t!("macros.press")
    } else {
        t!("macros.release")
    }
    .into()
}

fn target_action(target: MacroTarget) -> KeyAction {
    match target {
        MacroTarget::Key(usage) => KeyAction::Key(usage),
        MacroTarget::Mouse(mask) => KeyAction::Mouse(MouseButtons(mask)),
    }
}

fn target_label(target: MacroTarget) -> SharedString {
    label(target_action(target))
}

fn target_short_label(target: MacroTarget) -> SharedString {
    short_label(target_action(target))
}

/// What the list says about a slot: how many events it has.
fn slot_summary(m: &MacroDraft) -> SharedString {
    match m.events.len() {
        0 => t!("macros.slot.empty"),
        1 => t!("macros.slot.one_event"),
        count => t!("macros.slot.events", count = count),
    }
    .into()
}

/// The field of one event's wait, and what it changes.
struct DelayInput {
    slot: usize,
    state: Entity<InputState>,
    _subscription: Subscription,
}

pub struct MacroPage {
    document: Entity<MacroDocument>,
    keymap: Entity<KeymapDocument>,
    selected: usize,
    count_input: Entity<InputState>,
    delay_inputs: BTreeMap<EventId, DelayInput>,
    /// The add button and the remove button of each event, so focus can move to the next one
    /// when the focused event is removed.
    add_focus: FocusHandle,
    remove_focus: BTreeMap<EventId, FocusHandle>,
    /// Keeps keyboard focus on the page when its background is clicked.
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl MacroPage {
    pub fn new(
        document: Entity<MacroDocument>,
        keymap: Entity<KeymapDocument>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let count_input = cx.new(|cx| COUNT_RANGE.state(window, cx));
        let subscriptions = vec![
            cx.observe_in(&document, window, |this, _, window, cx| {
                this.sync_inputs(window, cx);
                cx.notify();
            }),
            // The page names the keys that run each macro.
            cx.observe(&keymap, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &count_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.commit_count(window, cx);
                    }
                },
            ),
        ];
        let mut page = MacroPage {
            document,
            keymap,
            selected: 0,
            count_input,
            delay_inputs: BTreeMap::new(),
            add_focus: cx.focus_handle(),
            remove_focus: BTreeMap::new(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        page.sync_inputs(window, cx);
        page
    }

    /// Moves keyboard focus into the page. The shell calls this when the page is opened.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
    }

    /// The selected macro, if the macros are loaded.
    fn current(&self, cx: &App) -> Option<MacroDraft> {
        let macros = self.document.read(cx).macros().loaded()?;
        Some(macros.get(self.selected).clone())
    }

    /// Makes the fields show the selected macro: one wait field for each of its events. A
    /// field that has focus keeps what is typed in it.
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.current(cx) else {
            self.delay_inputs.clear();
            self.remove_focus.clear();
            return;
        };
        let slot = self.selected;
        self.delay_inputs
            .retain(|id, input| input.slot == slot && current.event(*id).is_some());
        self.remove_focus
            .retain(|id, _| current.event(*id).is_some());
        for (id, event) in &current.events {
            let id = *id;
            let text = SharedString::from(event.delay.to_string());
            if let Some(input) = self.delay_inputs.get(&id) {
                Self::show(&input.state.clone(), text, window, cx);
            } else {
                let state = cx.new(|cx| DELAY_RANGE.state(window, cx).default_value(text));
                let subscription = cx.subscribe_in(
                    &state,
                    window,
                    move |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            this.commit_delay(slot, id, window, cx);
                        }
                    },
                );
                self.delay_inputs.insert(
                    id,
                    DelayInput {
                        slot,
                        state,
                        _subscription: subscription,
                    },
                );
            }
            self.remove_focus
                .entry(id)
                .or_insert_with(|| cx.focus_handle());
        }
        let count = SharedString::from(current.count.to_string());
        Self::show(&self.count_input.clone(), count, window, cx);
    }

    /// Puts `text` in the field `state`, unless it has focus and so may be being typed in.
    fn show(
        state: &Entity<InputState>,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = state.read(cx).focus_handle(cx).is_focused(window);
        if !focused && state.read(cx).value() != text {
            state.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// The number typed in `state`, if it is one. Fractions are rounded.
    fn typed_number(state: &Entity<InputState>, cx: &App) -> Option<u64> {
        let value = state.read(cx).value();
        let number = value.trim().parse::<f64>().ok()?;
        (number.is_finite() && number >= 0.).then(|| number.round() as u64)
    }

    fn edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let slot = self.selected;
        self.document
            .update(cx, |document, cx| document.edit(slot, edit, cx));
    }

    /// Takes the wait typed for `id`, rounded to what the keyboard can wait, and shows what the
    /// macro then has, which a number that was not taken puts back.
    fn commit_delay(
        &mut self,
        slot: usize,
        id: EventId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.delay_inputs.get(&id).map(|input| input.state.clone()) else {
            return;
        };
        if let Some(ms) = Self::typed_number(&state, cx) {
            let delay = slots::delay_from_ms(ms);
            self.document.update(cx, |document, cx| {
                document.edit(slot, Edit::Delay(id, delay), cx)
            });
        }
        let delay = self
            .document
            .read(cx)
            .macros()
            .loaded()
            .and_then(|m| m.get(slot).event(id).map(|e| e.delay));
        if let Some(delay) = delay {
            state.update(cx, |state, cx| {
                state.set_value(SharedString::from(delay.to_string()), window, cx)
            });
        }
    }

    fn commit_count(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.count_input.clone();
        if let Some(count) = Self::typed_number(&state, cx) {
            let count = count.clamp(1, u64::from(MAX_COUNT)) as u16;
            self.edit(Edit::Count(count), cx);
        }
        if let Some(current) = self.current(cx) {
            state.update(cx, |state, cx| {
                state.set_value(SharedString::from(current.count.to_string()), window, cx)
            });
        }
    }

    /// Takes what was typed in the fields of the selected macro and not taken yet, before
    /// another macro is shown. A field that loses focus to the slot button may not have
    /// reported it by then, and its field goes away with the macro.
    fn commit_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.current(cx) else {
            return;
        };
        let typed: Vec<(usize, EventId)> = self
            .delay_inputs
            .iter()
            .filter(|(id, input)| {
                let shown = current.event(**id).map(|e| e.delay.to_string());
                Some(input.state.read(cx).value().to_string()) != shown
            })
            .map(|(id, input)| (input.slot, *id))
            .collect();
        for (slot, id) in typed {
            self.commit_delay(slot, id, window, cx);
        }
        if self.count_input.read(cx).value() != current.count.to_string() {
            self.commit_count(window, cx);
        }
    }

    fn select_slot(&mut self, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected == slot {
            return;
        }
        self.commit_typed(window, cx);
        self.selected = slot;
        self.sync_inputs(window, cx);
        cx.notify();
    }

    /// Removes `id` and moves focus to the remove button of the next event, or of the previous
    /// one after the last, or to the add button once none is left.
    fn remove_event(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.current(cx) else {
            return;
        };
        let ids: Vec<EventId> = current.events.iter().map(|(i, _)| *i).collect();
        let Some(ix) = ids.iter().position(|i| *i == id) else {
            return;
        };
        let next = ids
            .get(ix + 1)
            .or_else(|| ix.checked_sub(1).map(|p| &ids[p]));
        self.edit(Edit::Remove(id), cx);
        let target = next
            .and_then(|next| self.remove_focus.get(next))
            .unwrap_or(&self.add_focus);
        target.focus(window, cx);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let undone = self.document.update(cx, |document, cx| document.undo(cx));
        // Show the macro that changed back.
        if let Some(slot) = undone {
            self.select_slot(slot, window, cx);
        }
    }

    /// Fills `menu` with every key, by section, and the mouse buttons. `current` is checked;
    /// picking calls `pick`.
    fn target_menu(
        menu: PopupMenu,
        current: Option<MacroTarget>,
        page: Entity<Self>,
        pick: impl Fn(&mut Self, MacroTarget, &mut Context<Self>) + Copy + 'static,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let rem = window.rem_size();
        let item = move |target: MacroTarget, page: &Entity<Self>, window: &mut Window| {
            PopupMenuItem::new(target_label(target))
                .checked(Some(target) == current)
                .on_click(window.listener_for(page, move |this: &mut Self, _, _, cx| {
                    pick(this, target, cx)
                }))
        };
        let menu = key_sections()
            .into_iter()
            .fold(menu, |menu, (title, usages)| {
                let page = page.clone();
                menu.submenu(title, window, cx, move |submenu, window, _| {
                    // Long sections scroll rather than run off the window.
                    let submenu = submenu.scrollable(true).max_h(rems(24.).to_pixels(rem));
                    usages.iter().fold(submenu, |submenu, usage| {
                        submenu.item(item(MacroTarget::Key(*usage), &page, window))
                    })
                })
            });
        menu.submenu(
            t!("keymap.group.mouse"),
            window,
            cx,
            move |submenu, window, _| {
                MOUSE_BUTTONS.iter().fold(submenu, |submenu, mask| {
                    submenu.item(item(MacroTarget::Mouse(*mask), &page, window))
                })
            },
        )
    }

    fn render_slot(&self, slot: usize, m: &MacroDraft, cx: &mut Context<Self>) -> AnyElement {
        let name = slot_name(slot);
        let summary = slot_summary(m);
        let muted = cx.theme().muted_foreground;
        Button::new(("macro-slot", slot))
            .ghost()
            .w_full()
            .selected(slot == self.selected)
            .accessibility_label(SharedString::from(format!("{name}, {summary}")))
            .on_click(cx.listener(move |this, _, window, cx| this.select_slot(slot, window, cx)))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .justify_between()
                    .child(div().text_sm().child(name))
                    .child(div().text_xs().text_color(muted).truncate().child(summary)),
            )
            .into_any_element()
    }

    fn render_slots(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(macros) = self.document.read(cx).macros().loaded() else {
            return div().into_any_element();
        };
        let slots: Vec<MacroDraft> = (0..SLOTS).map(|slot| macros.get(slot).clone()).collect();
        v_flex()
            .gap_1()
            .children(
                slots
                    .iter()
                    .enumerate()
                    .map(|(slot, m)| self.render_slot(slot, m, cx)),
            )
            .into_any_element()
    }

    /// Names the keys that run the selected macro, or says how to give it one: a macro does
    /// nothing until a key runs it.
    fn render_keys(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let keymap = self.keymap.read(cx).keymap().loaded()?;
        let keys = keymap.keys_running_macro(self.selected as u8);
        let text: SharedString = if keys.is_empty() {
            t!("macros.no_keys").into()
        } else {
            let names: Vec<String> = keys
                .iter()
                .map(|(layer, pos)| {
                    let key = pos.key().map_or("", |key| key.label);
                    match layer {
                        Layer::Base => key.to_owned(),
                        Layer::Fn => t!("macros.key_on_fn", key = key).into_owned(),
                    }
                })
                .collect();
            let separator = t!("macros.key_separator");
            t!("macros.keys", keys = names.join(&separator)).into()
        };
        Some(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element(),
        )
    }

    fn render_repeat(&self, m: &MacroDraft, cx: &mut Context<Self>) -> AnyElement {
        let label: SharedString = t!("macros.repeat").into();
        let page = cx.entity();
        let choice = page::choice_button(
            "macro-repeat",
            REPEAT_WIDTH,
            label.clone(),
            REPEATS.map(|r| (r, repeat_label(r))).to_vec(),
            m.repeat,
            &page,
            |this: &mut Self, repeat, cx| this.edit(Edit::Repeat(repeat), cx),
        );
        let count = (m.repeat == RepeatMode::Count).then(|| {
            NumberField::new(
                &self.count_input,
                COUNT_RANGE,
                COUNT_WIDTH,
                t!("macros.count"),
                t!("macros.times"),
            )
        });
        Field::new(label, h_flex().gap_2().child(choice).children(count)).into_any_element()
    }

    fn render_toolbar(&self, m: &MacroDraft, cx: &mut Context<Self>) -> impl IntoElement {
        let has_undo = self.document.read(cx).has_undo_history();
        let page = cx.entity();
        let full = m.events.len() + 2 > MAX_EVENTS;
        h_flex()
            .gap_2()
            .child(
                Button::new("macro-add")
                    .track_focus(&self.add_focus)
                    .small()
                    .icon(IconName::Plus)
                    .label(t!("macros.add"))
                    .dropdown_caret(true)
                    .disabled(full)
                    .dropdown_menu(move |menu, window, cx| {
                        Self::target_menu(
                            menu,
                            None,
                            page.clone(),
                            |this, target, cx| this.edit(Edit::AddTap(target), cx),
                            window,
                            cx,
                        )
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!(
                        "macros.count_of",
                        count = m.events.len(),
                        max = MAX_EVENTS
                    )),
            )
            .child(div().flex_1())
            .child(
                Button::new("macro-clear")
                    .small()
                    .label(t!("macros.clear"))
                    .disabled(m.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| this.edit(Edit::Clear, cx))),
            )
            .child(
                Button::new("macro-undo")
                    .small()
                    .icon(IconName::Undo2)
                    .label(t!("macros.undo"))
                    .tooltip_with_action(t!("macros.undo"), &Undo, Some(CONTEXT))
                    .disabled(!has_undo)
                    .on_click(cx.listener(|this, _, window, cx| this.undo(&Undo, window, cx))),
            )
    }

    fn render_header_row(&self, cx: &App) -> impl IntoElement {
        let cell =
            |width: Rems, text: SharedString| div().w(width).flex_none().truncate().child(text);
        h_flex()
            .gap(COLUMN_GAP)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(div().w(NUMBER_WIDTH).flex_none())
            .child(cell(ACTION_WIDTH, t!("macros.column.action").into()))
            .child(cell(TARGET_WIDTH, t!("macros.column.target").into()))
            .child(cell(DELAY_WIDTH, t!("macros.column.delay").into()))
    }

    /// The row of the event `id` at `ix`, once the page has its fields: they are made when the
    /// macro changes, just after the change is drawn.
    fn render_event(
        &self,
        ix: usize,
        last: usize,
        id: EventId,
        event: MacroEvent,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.delay_inputs.get(&id)?.state.clone();
        let remove_focus = self.remove_focus.get(&id)?.clone();
        let page = cx.entity();
        let step = ix + 1;
        let press = is_press(&event);
        let target = target(&event);
        let action = page::choice_button(
            ("macro-event-action", id.ix()),
            ACTION_WIDTH,
            t!("macros.action_of", step = step).into(),
            [true, false].map(|p| (p, action_label(p))).to_vec(),
            press,
            &page,
            move |this: &mut Self, press, cx| this.edit(Edit::Press(id, press), cx),
        );
        let target_name = t!("macros.target_of", step = step);
        let target_button = Button::new(("macro-event-target", id.ix()))
            .outline()
            .small()
            .w(TARGET_WIDTH)
            .dropdown_caret(true)
            .label(target_short_label(target))
            .accessibility_label(SharedString::from(format!(
                "{target_name}: {}",
                target_label(target)
            )))
            .when(target_short_label(target) != target_label(target), |this| {
                this.tooltip(target_label(target))
            })
            .dropdown_menu(move |menu, window, cx| {
                Self::target_menu(
                    menu,
                    Some(target),
                    page.clone(),
                    move |this, target, cx| this.edit(Edit::Target(id, target), cx),
                    window,
                    cx,
                )
            });
        let delay = NumberField::new(
            &input,
            DELAY_RANGE,
            DELAY_WIDTH,
            t!("macros.delay_of", step = step),
            t!("macros.ms"),
        );
        let icon_button = |id_name: &'static str, icon: Icon, name: SharedString| {
            Button::new((id_name, id.ix()))
                .ghost()
                .small()
                .icon(icon)
                .accessibility_label(name)
        };
        let up = icon_button(
            "macro-event-up",
            Icon::new(IconName::ArrowUp),
            t!("macros.move_up_of", step = step).into(),
        )
        .disabled(ix == 0)
        .on_click(cx.listener(move |this, _, _, cx| this.edit(Edit::Move(id, true), cx)));
        let down = icon_button(
            "macro-event-down",
            Icon::new(IconName::ArrowDown),
            t!("macros.move_down_of", step = step).into(),
        )
        .disabled(ix == last)
        .on_click(cx.listener(move |this, _, _, cx| this.edit(Edit::Move(id, false), cx)));
        let remove = icon_button(
            "macro-event-remove",
            Icon::new(AppIconName::Trash),
            t!("macros.remove_of", step = step).into(),
        )
        .track_focus(&remove_focus)
        .tooltip(t!("macros.remove"))
        .on_click(cx.listener(move |this, _, window, cx| this.remove_event(id, window, cx)));
        let muted = cx.theme().muted_foreground;
        Some(
            h_flex()
                .id(("macro-event", id.ix()))
                .gap(COLUMN_GAP)
                .child(
                    div()
                        .w(NUMBER_WIDTH)
                        .flex_none()
                        .text_sm()
                        .text_color(muted)
                        .child(step.to_string()),
                )
                .child(action)
                .child(target_button)
                .child(delay)
                .child(h_flex().w(ICON_BUTTON_WIDTH).flex_none().child(up))
                .child(h_flex().w(ICON_BUTTON_WIDTH).flex_none().child(down))
                .child(h_flex().w(ICON_BUTTON_WIDTH).flex_none().child(remove))
                .into_any_element(),
        )
    }

    fn render_events(&self, m: &MacroDraft, cx: &mut Context<Self>) -> AnyElement {
        if m.is_empty() {
            return div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("macros.empty"))
                .into_any_element();
        }
        let last = m.events.len() - 1;
        let rows: Vec<AnyElement> = m
            .events
            .iter()
            .enumerate()
            .filter_map(|(ix, (id, event))| self.render_event(ix, last, *id, *event, cx))
            .collect();
        v_flex()
            .gap_2()
            .child(self.render_header_row(cx))
            .children(rows)
            .into_any_element()
    }

    fn render_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = self.current(cx) else {
            return div().into_any_element();
        };
        v_flex()
            .w(editor_width())
            .gap_6()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(slot_name(self.selected)),
                    )
                    .children(self.render_keys(cx)),
            )
            .child(self.render_repeat(&m, cx))
            .child(
                v_flex()
                    .gap_3()
                    .child(self.render_toolbar(&m, cx))
                    .child(self.render_events(&m, cx)),
            )
            .into_any_element()
    }

    fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let document = self.document.read(cx);
        let Some(macros) = document.macros().loaded() else {
            return Vec::new();
        };
        let theme = cx.theme();
        let (danger, warning, muted) = (theme.danger, theme.warning, theme.muted_foreground);
        let mut notices = Vec::new();
        if let Some(error) = document.write_error() {
            let retry = Button::new("macros-write-again")
                .small()
                .label(t!("macros.write_again"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.document
                        .update(cx, |document, cx| document.retry_write(cx))
                }));
            notices.push(
                page::notice(
                    Some((IconName::CircleX, danger)),
                    t!("macros.write_failed").into(),
                    Some(error.clone()),
                    Some(retry),
                    cx,
                )
                .w(keyboard::WIDTH)
                .into_any_element(),
            );
        }
        if let Some(error) = document.save_error() {
            notices.push(
                page::notice(
                    Some((IconName::TriangleAlert, warning)),
                    t!("macros.save_failed").into(),
                    Some(error.clone()),
                    None,
                    cx,
                )
                .w(keyboard::WIDTH)
                .into_any_element(),
            );
        }
        if !macros.is_stored() && !macros.has_events() {
            notices.push(
                div()
                    .w(keyboard::WIDTH)
                    .text_sm()
                    .text_color(muted)
                    .child(t!("macros.not_written"))
                    .into_any_element(),
            );
        }
        notices
    }

    /// What the page shows instead of the macros while it has none.
    fn render_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let muted = cx.theme().muted_foreground;
        match self.document.read(cx).macros() {
            Loadable::Loaded(_) => None,
            // The macros are read from this computer, without waiting for the keyboard.
            Loadable::Idle | Loadable::Loading => Some(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t!("keyboard.not_connected"))
                    .into_any_element(),
            ),
            Loadable::Failed(reason) => Some(
                page::notice(
                    None,
                    t!("macros.load_failed").into(),
                    Some(reason.clone()),
                    Some(
                        Button::new("macros-reload")
                            .small()
                            .label(t!("macros.retry"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.document.update(cx, |document, cx| document.reload(cx))
                            })),
                    ),
                    cx,
                )
                .w(keyboard::WIDTH)
                .into_any_element(),
            ),
        }
    }
}

impl Render for MacroPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.render_status(cx);
        let loaded = status.is_none();

        // The header stays in place; the list of slots and the editor scroll on their own when
        // the window is short.
        v_flex()
            .id("macros-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .track_focus(&self.focus_handle)
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::undo))
            .child(
                v_flex()
                    .flex_none()
                    .p(page::INSET)
                    .gap_6()
                    .child(PageHeader::new(t!("macros.title")))
                    .children(status)
                    .when(loaded, |this| this.children(self.render_notices(cx))),
            )
            .when(loaded, |this| {
                this.child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .items_stretch()
                        .child(
                            div()
                                .id("macro-slots")
                                .flex_none()
                                .w(rems(SLOT_LIST_WIDTH.0 + page::INSET.0))
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(
                                    div()
                                        .pl(page::INSET)
                                        .pb(page::INSET)
                                        .child(self.render_slots(cx)),
                                ),
                        )
                        .child(
                            div()
                                .id("macro-editor")
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(
                                    div()
                                        .pl(SLOT_GAP)
                                        .pr(page::INSET)
                                        .pb(page::INSET)
                                        .child(self.render_editor(cx)),
                                ),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use bridge75_core::hid::Usage;
    use bridge75_core::matrix::{KeyBitmap, KeyPos};
    use bridge75_core::profile::KeymapProfile;
    use gpui_kit::component::kbd::Kbd;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, Bounds, TestAppContext, WindowBounds, WindowOptions, px, size,
    };

    use super::*;

    fn key(name: &str) -> MacroTarget {
        MacroTarget::Key(name.parse::<Usage>().unwrap())
    }

    /// The page in a headless window, over macros that never reach a real keyboard. Caps Lock
    /// runs macro 0.
    fn open(
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<MacroPage>, Entity<MacroDocument>) {
        let mut document = None;
        let (window, page) = cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            crate::number_field::init(cx);
            cx.set_global(crate::preferences::Preferences::default());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1180.), px(800.)),
                })),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let mut stored = KeymapProfile::default();
                let caps: KeyPos = "caps".parse().unwrap();
                stored.base.insert(caps, "macro:0".parse().unwrap());
                let keymap = cx.new(|cx| {
                    KeymapDocument::for_test(
                        Some(stored),
                        KeyBitmap::EMPTY,
                        KeyboardStore::none(),
                        cx,
                    )
                });
                let macros = cx.new(|cx| MacroDocument::for_test(None, KeyboardStore::none(), cx));
                document = Some(macros.clone());
                let page = cx.new(|cx| MacroPage::new(macros, keymap, window, cx));
                page.update(cx, |page, cx| page.focus(window, cx));
                page
            })
            .unwrap()
        });
        (window, page, document.unwrap())
    }

    fn current(document: &Entity<MacroDocument>, slot: usize, cx: &App) -> MacroDraft {
        document
            .read(cx)
            .macros()
            .loaded()
            .unwrap()
            .get(slot)
            .clone()
    }

    fn ids(document: &Entity<MacroDocument>, slot: usize, cx: &App) -> Vec<EventId> {
        current(document, slot, cx)
            .events
            .iter()
            .map(|(id, _)| *id)
            .collect()
    }

    #[gpui_kit::test]
    fn events_are_added_changed_and_undone(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        let undo = if cx.update(|cx| cx.platform_info().is_mac()) {
            "cmd-z"
        } else {
            "ctrl-z"
        };
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            page.update(cx, |page, cx| {
                page.edit(Edit::AddTap(key("a")), cx);
                page.edit(Edit::AddTap(MacroTarget::Mouse(1)), cx);
            });
            window.render_frame(cx);
            let events = ids(&document, 0, cx);
            assert_eq!(events.len(), 4);
            page.update(cx, |page, cx| {
                page.edit(Edit::Target(events[0], key("b")), cx)
            });
            assert_eq!(
                target(current(&document, 0, cx).event(events[0]).unwrap()),
                key("b")
            );

            window.press(undo, cx);
            assert_eq!(
                target(current(&document, 0, cx).event(events[0]).unwrap()),
                key("a")
            );
            window.render_frame(cx);
            assert!(Kbd::binding_for_action(&Undo, Some(CONTEXT), window).is_some());

            window.click("macro-clear", cx);
            assert!(current(&document, 0, cx).is_empty());
        })
        .unwrap();
    }

    /// Runs `f` in the window, renders and lets deferred work finish, such as the page
    /// following a change of the macros.
    fn step(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        f: impl FnOnce(&mut Window, &mut App),
    ) {
        cx.update_window(window, |_, window, cx| {
            f(window, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_typed_wait_is_rounded_to_the_keyboard_steps(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| page.edit(Edit::AddTap(key("a")), cx))
        });
        step(cx, window, |window, cx| {
            let id = ids(&document, 0, cx)[0];
            let state = page.read(cx).delay_inputs[&id].state.clone();
            assert_eq!(state.read(cx).value(), "20");
            state.update(cx, |state, cx| state.set_value("101", window, cx));
            page.update(cx, |page, cx| page.commit_delay(0, id, window, cx));
            assert_eq!(current(&document, 0, cx).event(id).unwrap().delay, 100);
            assert_eq!(state.read(cx).value(), "100");

            // Something that is not a number puts back the wait the macro has.
            state.update(cx, |state, cx| state.set_value("", window, cx));
            page.update(cx, |page, cx| page.commit_delay(0, id, window, cx));
            assert_eq!(state.read(cx).value(), "100");
        });
    }

    #[gpui_kit::test]
    fn each_slot_has_its_own_macro(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, _| {});
        step(cx, window, |window, cx| {
            window.click(("macro-slot", 3usize), cx);
            assert_eq!(page.read(cx).selected, 3);
            page.update(cx, |page, cx| {
                page.edit(Edit::Repeat(RepeatMode::Count), cx);
                page.edit(Edit::AddTap(key("enter")), cx);
            });
        });
        step(cx, window, |window, cx| {
            assert!(current(&document, 0, cx).is_empty());
            assert_eq!(current(&document, 3, cx).repeat, RepeatMode::Count);

            let state = page.read(cx).count_input.clone();
            state.update(cx, |state, cx| state.set_value("0", window, cx));
            page.update(cx, |page, cx| page.commit_count(window, cx));
            // At least once.
            assert_eq!(current(&document, 3, cx).count, 1);
            state.update(cx, |state, cx| state.set_value("5", window, cx));
            page.update(cx, |page, cx| page.commit_count(window, cx));
            assert_eq!(current(&document, 3, cx).count, 5);
        });
        step(cx, window, |window, cx| {
            // A wait typed but not taken yet is taken when another slot is shown.
            let id = ids(&document, 3, cx)[0];
            let delay = page.read(cx).delay_inputs[&id].state.clone();
            delay.update(cx, |state, cx| state.set_value("40", window, cx));
            page.update(cx, |page, cx| page.select_slot(0, window, cx));
            assert_eq!(current(&document, 3, cx).event(id).unwrap().delay, 40);
            assert_eq!(current(&document, 3, cx).count, 5);

            // Undo shows the slot it changed back.
            page.update(cx, |page, cx| page.undo(&Undo, window, cx));
            assert_eq!(page.read(cx).selected, 3);
            assert_eq!(current(&document, 3, cx).event(id).unwrap().delay, 20);
        });
    }

    #[gpui_kit::test]
    fn the_count_steps_by_its_buttons_and_keys(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| {
                page.edit(Edit::Repeat(RepeatMode::Count), cx)
            })
        });
        let state = cx.update(|cx| page.read(cx).count_input.clone());
        let id = state.entity_id();
        step(cx, window, |window, cx| {
            // The frame of `NumberInput` would report the focus of `state` a second time, which
            // panics while assistive technology is connected. Tests can't connect it.
            assert!(window.try_find(("number-input", id)).is_none());
            window.click(("number-field-decrease", id), cx);
        });
        step(cx, window, |window, cx| {
            // At least once.
            assert_eq!(state.read(cx).value(), "1");
            window.click(("number-field-increase", id), cx);
        });
        step(cx, window, |window, cx| {
            assert_eq!(state.read(cx).value(), "2");
            assert!(state.read(cx).focus_handle(cx).is_focused(window));
            // The button left focus in the field, so the number is not written yet.
            assert_eq!(current(&document, 0, cx).count, 1);
            window.press("up", cx);
        });
        step(cx, window, |window, cx| {
            assert_eq!(state.read(cx).value(), "3");
            window.press("down", cx);
        });
        step(cx, window, |window, cx| {
            assert_eq!(state.read(cx).value(), "2");
            window.press("enter", cx);
        });
        cx.update(|cx| assert_eq!(current(&document, 0, cx).count, 2));
    }

    #[gpui_kit::test]
    fn removing_an_event_moves_focus_to_the_next_one(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| page.edit(Edit::AddTap(key("a")), cx))
        });
        let events = cx.update(|cx| ids(&document, 0, cx));
        step(cx, window, |window, cx| {
            page.update(cx, |page, cx| page.remove_event(events[0], window, cx))
        });
        step(cx, window, |window, cx| {
            assert!(page.read(cx).remove_focus[&events[1]].is_focused(window));
            page.update(cx, |page, cx| page.remove_event(events[1], window, cx));
        });
        step(cx, window, |window, cx| {
            assert!(page.read(cx).add_focus.is_focused(window));
            assert!(page.read(cx).delay_inputs.is_empty());
        });
    }

    #[gpui_kit::test]
    fn the_editor_names_the_keys_that_run_the_macro(cx: &mut TestAppContext) {
        let (_, page, _) = open(cx);
        cx.update(|cx| {
            let keymap = page.read(cx).keymap.read(cx).keymap().loaded().unwrap();
            let keys = keymap.keys_running_macro(0);
            assert_eq!(keys, [(Layer::Base, "caps".parse().unwrap())]);
            assert!(keymap.keys_running_macro(1).is_empty());
        });
    }

    #[test]
    fn an_event_row_fits_the_editor() {
        let columns = [
            NUMBER_WIDTH,
            ACTION_WIDTH,
            TARGET_WIDTH,
            DELAY_WIDTH,
            ICON_BUTTON_WIDTH,
            ICON_BUTTON_WIDTH,
            ICON_BUTTON_WIDTH,
        ];
        let row = columns.iter().map(|w| w.0).sum::<f32>() + COLUMN_GAP.0 * 6.;
        assert!(row <= editor_width().0, "{row} rem");
        assert!(REPEAT_WIDTH.0 + COUNT_WIDTH.0 + 0.5 <= editor_width().0);
    }
}
