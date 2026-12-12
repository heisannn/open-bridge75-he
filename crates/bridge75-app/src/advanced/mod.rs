//! Advanced keys: forty slots, each a Mod-Tap, a Toggle or a DKS, run by the keys assigned to them
//! on the keymap page.
//!
//! The slots are listed beside the editor of the selected one. A change is written at once; a
//! number is written when its field is left or Enter is pressed in it.

mod document;
mod slots;

use bridge75_core::advanced::{AdvancedKey, Dks, DksAction, MAX_HOLD_MS, MIN_HOLD_MS, ModTap};
use bridge75_core::he::{MAX_TRAVEL, Travel};
use bridge75_core::keymap::{KeyAction, Layer};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    FontWeight, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Rems, Render,
    SharedString, Styled as _, Subscription, Window, actions, div, rems,
};
use rust_i18n::t;

use crate::document::{Loadable, MIN_TRAVEL};
use crate::keyboard;
use crate::keymap::KeymapDocument;
use crate::keymap::assignment::{Category, label, short_label};
use crate::number_field::{NumberField, NumberRange};
use crate::page::{self, Field, PageHeader};
use crate::session::Session;
use crate::store::KeyboardStore;
pub use document::AdvancedDocument;
use slots::{Edit, Kind, SLOTS, hold_time_from_ms};

actions!(
    advanced,
    [
        /// Undo the newest change of the advanced keys.
        Undo,
    ]
);

/// Key context of the whole page.
const CONTEXT: &str = "AdvancedPage";

/// Width of the list of slots.
const SLOT_LIST_WIDTH: Rems = rems(13.);
/// Space between the list of slots and the editor.
const SLOT_GAP: Rems = rems(1.5);
/// Width of the slot number in the list, so the kinds line up.
const SLOT_NUMBER_WIDTH: Rems = rems(1.25);

const KIND_WIDTH: Rems = rems(10.);
/// Width of the key buttons of a Mod-Tap and a Toggle, and of the hold time.
const KEY_WIDTH: Rems = rems(10.);
const HOLD_TIME_WIDTH: Rems = rems(9.);

/// Widths of the columns of the DKS table. A row fits the editor, which takes the width of the
/// board that the list of slots leaves; the test below keeps them in step.
const ROW_KEY_WIDTH: Rems = rems(7.5);
const STAGE_WIDTH: Rems = rems(6.);
/// Space between the columns.
const COLUMN_GAP: Rems = rems(0.5);

/// The numbers the hold time and the DKS points take.
const HOLD_TIME_RANGE: NumberRange = NumberRange {
    min: MIN_HOLD_MS as f64,
    max: MAX_HOLD_MS as f64,
    step: 10.,
};
const POINT_RANGE: NumberRange = NumberRange {
    min: MIN_TRAVEL.mm(),
    max: Travel::MAX.mm(),
    step: 0.1,
};

/// The kinds in the order of their menu.
const KINDS: [Kind; 4] = [Kind::Empty, Kind::ModTap, Kind::Toggle, Kind::Dks];

/// What a key can do in a DKS stage, in the order of the menu.
const STAGE_ACTIONS: [DksAction; 4] = [
    DksAction::Release,
    DksAction::Tap,
    DksAction::Hold,
    DksAction::Repress,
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

/// Creates the advanced key document for `session`.
pub fn new(session: Entity<Session>, cx: &mut App) -> Entity<AdvancedDocument> {
    cx.new(|cx| AdvancedDocument::new(session, KeyboardStore::new(), cx))
}

fn editor_width() -> Rems {
    rems(keyboard::WIDTH.0 - SLOT_LIST_WIDTH.0 - SLOT_GAP.0)
}

fn slot_name(slot: usize) -> SharedString {
    label(KeyAction::Advanced(slot as u8))
}

fn kind_label(kind: Kind) -> SharedString {
    match kind {
        Kind::Empty => t!("advanced.kind.empty"),
        Kind::ModTap => t!("advanced.kind.mod_tap"),
        Kind::Toggle => t!("advanced.kind.toggle"),
        Kind::Dks => t!("advanced.kind.dks"),
    }
    .into()
}

fn stage_action_label(action: DksAction) -> SharedString {
    match action {
        DksAction::Release => t!("advanced.action.release"),
        DksAction::Tap => t!("advanced.action.tap"),
        DksAction::Hold => t!("advanced.action.hold"),
        DksAction::Repress => t!("advanced.action.repress"),
    }
    .into()
}

/// The keys of a slot in few words: the tap and the hold of a Mod-Tap, or the keys of the others.
fn keys_text(key: &AdvancedKey) -> SharedString {
    match key {
        AdvancedKey::ModTap(mt) => {
            format!("{} / {}", short_label(mt.tap), short_label(mt.hold)).into()
        }
        AdvancedKey::Toggle(toggle) => short_label(toggle.key),
        AdvancedKey::Dks(dks) => {
            let keys: Vec<SharedString> = dks
                .bindings
                .iter()
                .filter(|binding| binding.key != KeyAction::None)
                .map(|binding| short_label(binding.key))
                .collect();
            keys.join(", ").into()
        }
    }
}

/// Names `slot` with what it does, as the keymap page shows it. Before the advanced keys are
/// loaded it has only the name.
pub fn describe(document: &AdvancedDocument, slot: u8) -> SharedString {
    let name = label(KeyAction::Advanced(slot));
    let Some(keys) = document.keys().loaded() else {
        return name;
    };
    let key = keys.get(slot as usize);
    let what = key.map_or_else(
        || kind_label(Kind::Empty),
        |key| format!("{} {}", kind_label(Kind::of(Some(key))), keys_text(key)).into(),
    );
    t!("advanced.described", name = name, what = what).into()
}

/// A point as its field shows it, in mm.
fn point_text(point: Travel) -> SharedString {
    point.to_string().into()
}

/// The number typed in `state`, if it is one.
fn typed_number(state: &Entity<InputState>, cx: &App) -> Option<f64> {
    let number = state.read(cx).value().trim().parse::<f64>().ok()?;
    (number.is_finite() && number >= 0.).then_some(number)
}

pub struct AdvancedPage {
    document: Entity<AdvancedDocument>,
    keymap: Entity<KeymapDocument>,
    selected: usize,
    hold_time_input: Entity<InputState>,
    point_inputs: [Entity<InputState>; 4],
    /// Keeps keyboard focus on the page when its background is clicked.
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl AdvancedPage {
    pub fn new(
        document: Entity<AdvancedDocument>,
        keymap: Entity<KeymapDocument>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hold_time_input = cx.new(|cx| HOLD_TIME_RANGE.state(window, cx));
        let point_inputs = [(); 4].map(|_| cx.new(|cx| POINT_RANGE.state(window, cx)));
        let mut subscriptions = vec![
            cx.observe_in(&document, window, |this, _, window, cx| {
                this.sync_inputs(false, window, cx);
                cx.notify();
            }),
            // The page names the keys that run each slot.
            cx.observe(&keymap, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &hold_time_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.commit_hold_time(window, cx);
                    }
                },
            ),
        ];
        for (ix, input) in point_inputs.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.commit_point(ix, window, cx);
                    }
                },
            ));
        }
        let mut page = AdvancedPage {
            document,
            keymap,
            selected: 0,
            hold_time_input,
            point_inputs,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        page.sync_inputs(true, window, cx);
        page
    }

    /// Moves keyboard focus into the page. The shell calls this when the page is opened.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
    }

    /// The selected slot, if the advanced keys are loaded.
    fn current(&self, cx: &App) -> Option<Option<AdvancedKey>> {
        let keys = self.document.read(cx).keys().loaded()?;
        Some(keys.get(self.selected).cloned())
    }

    fn edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let slot = self.selected;
        self.document
            .update(cx, |document, cx| document.edit(slot, edit, cx));
    }

    /// Makes the fields show the selected slot. A field that has focus keeps what is typed in it,
    /// unless `force` says it now belongs to another slot.
    fn sync_inputs(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut show = |state: &Entity<InputState>, text: SharedString, cx: &mut Context<Self>| {
            let focused = state.read(cx).focus_handle(cx).is_focused(window);
            if (force || !focused) && state.read(cx).value() != text {
                state.update(cx, |state, cx| state.set_value(text, window, cx));
            }
        };
        match self.current(cx).flatten() {
            Some(AdvancedKey::ModTap(mt)) => {
                show(&self.hold_time_input, mt.hold_time.to_string().into(), cx)
            }
            Some(AdvancedKey::Dks(dks)) => {
                for (input, point) in self.point_inputs.iter().zip(dks.points) {
                    show(input, point_text(point), cx);
                }
            }
            Some(AdvancedKey::Toggle(_)) | None => {}
        }
    }

    /// Takes the hold time typed, rounded to what the keyboard can count, and shows what the slot
    /// then has, which a number that was not taken puts back.
    fn commit_hold_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.hold_time_input.clone();
        if let Some(ms) = typed_number(&state, cx) {
            self.edit(Edit::HoldTime(hold_time_from_ms(ms.round() as u64)), cx);
        }
        if let Some(Some(AdvancedKey::ModTap(mt))) = self.current(cx) {
            state.update(cx, |state, cx| {
                state.set_value(SharedString::from(mt.hold_time.to_string()), window, cx)
            });
        }
    }

    /// Takes the point typed for stage `ix` and shows what the slot then has: a point that passes
    /// another moves it along.
    fn commit_point(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.point_inputs[ix].clone();
        if let Some(mm) = typed_number(&state, cx) {
            let raw = (mm * 10.).round().min(f64::from(MAX_TRAVEL)) as u8;
            self.edit(Edit::Point(ix, Travel::from_raw(raw)), cx);
        }
        if let Some(Some(AdvancedKey::Dks(dks))) = self.current(cx) {
            let text = point_text(dks.points[ix]);
            state.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// Takes what was typed in the fields of the selected slot and not taken yet, before another
    /// slot is shown. A field that loses focus to the slot button may not have reported it by
    /// then.
    fn commit_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.current(cx).flatten() {
            Some(AdvancedKey::ModTap(mt)) => {
                if self.hold_time_input.read(cx).value() != mt.hold_time.to_string() {
                    self.commit_hold_time(window, cx);
                }
            }
            Some(AdvancedKey::Dks(dks)) => {
                for ix in 0..dks.points.len() {
                    if self.point_inputs[ix].read(cx).value() != point_text(dks.points[ix]) {
                        self.commit_point(ix, window, cx);
                    }
                }
            }
            Some(AdvancedKey::Toggle(_)) | None => {}
        }
    }

    fn select_slot(&mut self, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected == slot {
            return;
        }
        self.commit_typed(window, cx);
        self.selected = slot;
        self.sync_inputs(true, window, cx);
        cx.notify();
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let undone = self.document.update(cx, |document, cx| document.undo(cx));
        // Show the slot that changed back.
        if let Some(slot) = undone {
            self.select_slot(slot, window, cx);
        }
    }

    /// Fills `menu` with what a slot can send, by section. `current` is checked; picking calls
    /// `pick`. The Fn key and advanced keys are left out: how the keyboard treats them inside an
    /// advanced key is not known.
    fn action_menu(
        menu: PopupMenu,
        current: KeyAction,
        page: Entity<Self>,
        pick: impl Fn(&mut Self, KeyAction, &mut Context<Self>) + Copy + 'static,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let rem = window.rem_size();
        let item = move |action: KeyAction, page: &Entity<Self>, window: &mut Window| {
            PopupMenuItem::new(label(action))
                .checked(action == current)
                .on_click(window.listener_for(page, move |this: &mut Self, _, _, cx| {
                    pick(this, action, cx)
                }))
        };
        let menu = Category::ALL
            .into_iter()
            .filter(|category| !matches!(category, Category::General | Category::Advanced))
            .fold(menu, |menu, category| {
                let page = page.clone();
                menu.submenu(category.title(), window, cx, move |submenu, window, _| {
                    // Long sections scroll rather than run off the window.
                    let submenu = submenu.scrollable(true).max_h(rems(24.).to_pixels(rem));
                    category
                        .actions()
                        .into_iter()
                        .fold(submenu, |submenu, action| {
                            submenu.item(item(action, &page, window))
                        })
                })
            });
        menu.separator().item(item(KeyAction::None, &page, window))
    }

    /// A button that shows `current` and opens the menu of what can be sent instead.
    fn action_button(
        id: impl Into<ElementId>,
        width: Rems,
        name: SharedString,
        current: KeyAction,
        pick: impl Fn(&mut Self, KeyAction, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = cx.entity();
        let (full, short) = (label(current), short_label(current));
        Button::new(id)
            .outline()
            .small()
            .w(width)
            .dropdown_caret(true)
            .label(short.clone())
            .accessibility_label(SharedString::from(format!("{name}: {full}")))
            .when(short != full, |this| this.tooltip(full))
            .dropdown_menu(move |menu, window, cx| {
                Self::action_menu(menu, current, page.clone(), pick, window, cx)
            })
            .into_any_element()
    }

    fn render_slot(
        &self,
        slot: usize,
        key: Option<&AdvancedKey>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = slot_name(slot);
        let kind = kind_label(Kind::of(key));
        let keys = key.map(keys_text);
        let description = match &keys {
            Some(keys) => format!("{name}, {kind}, {keys}"),
            None => format!("{name}, {kind}"),
        };
        let muted = cx.theme().muted_foreground;
        Button::new(("advanced-slot", slot))
            .ghost()
            .w_full()
            .selected(slot == self.selected)
            .accessibility_label(SharedString::from(description))
            .on_click(cx.listener(move |this, _, window, cx| this.select_slot(slot, window, cx)))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .w(SLOT_NUMBER_WIDTH)
                            .flex_none()
                            .text_color(muted)
                            .child(slot.to_string()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .when(key.is_none(), |this| this.text_color(muted))
                            .child(kind),
                    )
                    .children(keys.map(|keys| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(keys)
                    })),
            )
            .into_any_element()
    }

    fn render_slots(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(keys) = self.document.read(cx).keys().loaded() else {
            return div().into_any_element();
        };
        let slots: Vec<Option<AdvancedKey>> =
            (0..SLOTS).map(|slot| keys.get(slot).cloned()).collect();
        v_flex()
            .gap_1()
            .children(
                slots
                    .iter()
                    .enumerate()
                    .map(|(slot, key)| self.render_slot(slot, key.as_ref(), cx)),
            )
            .into_any_element()
    }

    /// The keys that run the selected slot, each with the layer it is on when that is not the
    /// base layer.
    fn running_keys(&self, cx: &App) -> Option<Vec<String>> {
        let keymap = self.keymap.read(cx).keymap().loaded()?;
        let names = keymap
            .keys_running_advanced(self.selected as u8)
            .iter()
            .map(|(layer, pos)| {
                let key = pos.key().map_or("", |key| key.label);
                match layer {
                    Layer::Base => key.to_owned(),
                    Layer::Fn => t!("advanced.key_on_fn", key = key).into_owned(),
                }
            })
            .collect();
        Some(names)
    }

    /// Names the keys that run the selected slot, or says how to give it one: a slot does nothing
    /// until a key runs it.
    fn render_keys(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let names = self.running_keys(cx)?;
        let text: SharedString = if names.is_empty() {
            t!("advanced.no_keys").into()
        } else {
            let separator = t!("advanced.key_separator");
            t!("advanced.keys", keys = names.join(&separator)).into()
        };
        Some(self.render_muted(text, cx))
    }

    fn render_muted(&self, text: SharedString, cx: &App) -> AnyElement {
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text)
            .into_any_element()
    }

    fn render_kind(&self, kind: Kind, cx: &mut Context<Self>) -> impl IntoElement {
        let label: SharedString = t!("advanced.kind").into();
        let page = cx.entity();
        let choice = page::choice_button(
            "advanced-kind",
            KIND_WIDTH,
            label.clone(),
            KINDS.map(|k| (k, kind_label(k))).to_vec(),
            kind,
            &page,
            |this: &mut Self, kind, cx| this.edit(Edit::Kind(kind), cx),
        );
        let has_undo = self.document.read(cx).has_undo_history();
        h_flex()
            .items_end()
            .justify_between()
            .child(Field::new(label, choice))
            .child(
                Button::new("advanced-undo")
                    .small()
                    .icon(IconName::Undo2)
                    .label(t!("advanced.undo"))
                    .tooltip_with_action(t!("advanced.undo"), &Undo, Some(CONTEXT))
                    .disabled(!has_undo)
                    .on_click(cx.listener(|this, _, window, cx| this.undo(&Undo, window, cx))),
            )
    }

    fn render_mod_tap(&self, mt: ModTap, cx: &mut Context<Self>) -> AnyElement {
        let tap_name: SharedString = t!("advanced.tap").into();
        let hold_name: SharedString = t!("advanced.hold").into();
        let time_name: SharedString = t!("advanced.hold_time").into();
        let tap = Self::action_button(
            "advanced-tap",
            KEY_WIDTH,
            tap_name.clone(),
            mt.tap,
            |this, action, cx| this.edit(Edit::Tap(action), cx),
            cx,
        );
        let hold = Self::action_button(
            "advanced-hold",
            KEY_WIDTH,
            hold_name.clone(),
            mt.hold,
            |this, action, cx| this.edit(Edit::Hold(action), cx),
            cx,
        );
        let time = NumberField::new(
            &self.hold_time_input,
            HOLD_TIME_RANGE,
            HOLD_TIME_WIDTH,
            time_name.clone(),
            t!("advanced.ms"),
        );
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(Field::new(tap_name, tap))
                    .child(Field::new(hold_name, hold))
                    .child(Field::new(time_name, time)),
            )
            .child(self.render_muted(t!("advanced.mod_tap.description").into(), cx))
            .into_any_element()
    }

    fn render_toggle(&self, key: KeyAction, cx: &mut Context<Self>) -> AnyElement {
        let name: SharedString = t!("advanced.toggle.key").into();
        let button = Self::action_button(
            "advanced-toggle-key",
            KEY_WIDTH,
            name.clone(),
            key,
            |this, action, cx| this.edit(Edit::ToggleKey(action), cx),
            cx,
        );
        v_flex()
            .gap_4()
            .child(Field::new(name, button))
            .child(self.render_muted(t!("advanced.toggle.description").into(), cx))
            .into_any_element()
    }

    /// One row of the DKS table: `first` in the key column, then a cell for each stage.
    fn render_dks_row(first: impl IntoElement, stages: Vec<AnyElement>) -> impl IntoElement {
        h_flex()
            .gap(COLUMN_GAP)
            .child(div().w(ROW_KEY_WIDTH).flex_none().child(first))
            .children(
                stages
                    .into_iter()
                    .map(|stage| div().w(STAGE_WIDTH).flex_none().child(stage)),
            )
    }

    /// The row of the key in `row`. It has stages once it has a key.
    fn render_dks_binding(
        &self,
        row: usize,
        dks: &Dks,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let binding = dks.bindings.get(row)?;
        let shown_row = row + 1;
        let key = Self::action_button(
            ("advanced-row-key", row),
            ROW_KEY_WIDTH,
            t!("advanced.row_key", row = shown_row).into(),
            binding.key,
            move |this, action, cx| this.edit(Edit::RowKey(row, action), cx),
            cx,
        );
        let page = cx.entity();
        let stages = binding
            .stages
            .iter()
            .enumerate()
            .map(|(stage, action)| {
                if binding.key == KeyAction::None {
                    return div().into_any_element();
                }
                page::choice_button(
                    ("advanced-stage", row * dks.points.len() + stage),
                    STAGE_WIDTH,
                    t!("advanced.stage_of", stage = stage + 1, row = shown_row).into(),
                    STAGE_ACTIONS
                        .map(|action| (action, stage_action_label(action)))
                        .to_vec(),
                    *action,
                    &page,
                    move |this: &mut Self, action, cx| {
                        this.edit(Edit::Stage { row, stage, action }, cx)
                    },
                )
            })
            .collect();
        Some(Self::render_dks_row(key, stages).into_any_element())
    }

    fn render_dks(&self, dks: &Dks, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let header = |text: SharedString| {
            div()
                .text_xs()
                .text_color(muted)
                .truncate()
                .child(text)
                .into_any_element()
        };
        let headers = (0..dks.points.len())
            .map(|ix| {
                let stage = ix + 1;
                header(
                    if ix < 2 {
                        t!("advanced.stage_down", stage = stage)
                    } else {
                        t!("advanced.stage_up", stage = stage)
                    }
                    .into(),
                )
            })
            .collect();
        let points = self
            .point_inputs
            .iter()
            .enumerate()
            .map(|(ix, input)| {
                NumberField::new(
                    input,
                    POINT_RANGE,
                    STAGE_WIDTH,
                    t!("advanced.point_of", stage = ix + 1),
                    "",
                )
                .into_any_element()
            })
            .collect();
        let rows: Vec<AnyElement> = (0..dks.bindings.len())
            .filter_map(|row| self.render_dks_binding(row, dks, cx))
            .collect();
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(Self::render_dks_row(
                        header(t!("advanced.dks.key").into()),
                        headers,
                    ))
                    .child(Self::render_dks_row(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(t!("advanced.dks.point")),
                        points,
                    ))
                    .children(rows),
            )
            .child(self.render_muted(t!("advanced.dks.description").into(), cx))
            .child(self.render_muted(t!("advanced.dks.actions").into(), cx))
            .into_any_element()
    }

    fn render_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(key) = self.current(cx) else {
            return div().into_any_element();
        };
        let kind = Kind::of(key.as_ref());
        let is_run = self.running_keys(cx).is_some_and(|names| !names.is_empty());
        let settings = match &key {
            Some(AdvancedKey::ModTap(mt)) => Some(self.render_mod_tap(*mt, cx)),
            Some(AdvancedKey::Toggle(toggle)) => Some(self.render_toggle(toggle.key, cx)),
            Some(AdvancedKey::Dks(dks)) => Some(self.render_dks(dks, cx)),
            None => is_run.then(|| self.render_muted(t!("advanced.empty").into(), cx)),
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
            .child(self.render_kind(kind, cx))
            .children(settings)
            .into_any_element()
    }

    fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let document = self.document.read(cx);
        let Some(keys) = document.keys().loaded() else {
            return Vec::new();
        };
        let theme = cx.theme();
        let (danger, warning, muted) = (theme.danger, theme.warning, theme.muted_foreground);
        let mut notices = Vec::new();
        if let Some(error) = document.write_error() {
            let retry = Button::new("advanced-write-again")
                .small()
                .label(t!("advanced.write_again"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.document
                        .update(cx, |document, cx| document.retry_write(cx))
                }));
            notices.push(
                page::notice(
                    Some((IconName::CircleX, danger)),
                    t!("advanced.write_failed").into(),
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
                    t!("advanced.save_failed").into(),
                    Some(error.clone()),
                    None,
                    cx,
                )
                .w(keyboard::WIDTH)
                .into_any_element(),
            );
        }
        if !keys.is_stored() && !keys.has_keys() {
            notices.push(
                div()
                    .w(keyboard::WIDTH)
                    .text_sm()
                    .text_color(muted)
                    .child(t!("advanced.not_written"))
                    .into_any_element(),
            );
        }
        notices
    }

    /// What the page shows instead of the advanced keys while it has none.
    fn render_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.document.read(cx).keys() {
            Loadable::Loaded(_) => None,
            // The advanced keys are read from this computer, without waiting for the keyboard.
            Loadable::Idle | Loadable::Loading => {
                Some(self.render_muted(t!("keyboard.not_connected").into(), cx))
            }
            Loadable::Failed(reason) => Some(
                page::notice(
                    None,
                    t!("advanced.load_failed").into(),
                    Some(reason.clone()),
                    Some(
                        Button::new("advanced-reload")
                            .small()
                            .label(t!("advanced.retry"))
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

impl Render for AdvancedPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.render_status(cx);
        let loaded = status.is_none();

        // The header stays in place; the list of slots and the editor scroll on their own.
        v_flex()
            .id("advanced-page")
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
                    .child(PageHeader::new(t!("advanced.title")))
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
                                .id("advanced-slots")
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
                                .id("advanced-editor")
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
    use bridge75_core::advanced::{DKS_BINDINGS, Toggle};
    use bridge75_core::matrix::{KeyBitmap, KeyPos};
    use bridge75_core::profile::KeymapProfile;
    use gpui_kit::component::kbd::Kbd;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, Bounds, TestAppContext, WindowBounds, WindowOptions, px, size,
    };

    use super::*;

    fn key(name: &str) -> KeyAction {
        name.parse().unwrap()
    }

    /// The page in a headless window, over advanced keys that never reach a real keyboard. Caps
    /// Lock runs slot 0.
    fn open(
        cx: &mut TestAppContext,
    ) -> (
        AnyWindowHandle,
        Entity<AdvancedPage>,
        Entity<AdvancedDocument>,
    ) {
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
                stored.base.insert(caps, KeyAction::Advanced(0));
                let keymap = cx.new(|cx| {
                    KeymapDocument::for_test(
                        Some(stored),
                        KeyBitmap::EMPTY,
                        KeyboardStore::none(),
                        cx,
                    )
                });
                let advanced =
                    cx.new(|cx| AdvancedDocument::for_test(None, KeyboardStore::none(), cx));
                document = Some(advanced.clone());
                let page = cx.new(|cx| AdvancedPage::new(advanced, keymap, window, cx));
                page.update(cx, |page, cx| page.focus(window, cx));
                page
            })
            .unwrap()
        });
        (window, page, document.unwrap())
    }

    /// Runs `f` in the window, renders and lets deferred work finish, such as the page following
    /// a change of the advanced keys.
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

    fn slot(document: &Entity<AdvancedDocument>, slot: usize, cx: &App) -> Option<AdvancedKey> {
        document
            .read(cx)
            .keys()
            .loaded()
            .unwrap()
            .get(slot)
            .cloned()
    }

    fn mod_tap(document: &Entity<AdvancedDocument>, ix: usize, cx: &App) -> ModTap {
        match slot(document, ix, cx) {
            Some(AdvancedKey::ModTap(mt)) => mt,
            other => panic!("{other:?}"),
        }
    }

    fn dks(document: &Entity<AdvancedDocument>, ix: usize, cx: &App) -> Dks {
        match slot(document, ix, cx) {
            Some(AdvancedKey::Dks(dks)) => dks,
            other => panic!("{other:?}"),
        }
    }

    #[gpui_kit::test]
    fn a_mod_tap_is_made_and_its_hold_time_rounded(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| {
                page.edit(Edit::Kind(Kind::ModTap), cx);
                page.edit(Edit::Tap(key("esc")), cx);
                page.edit(Edit::Hold(key("lctrl")), cx);
            })
        });
        step(cx, window, |window, cx| {
            assert!(window.try_find("advanced-tap").is_some());
            assert!(window.try_find("advanced-hold").is_some());
            let state = page.read(cx).hold_time_input.clone();
            assert_eq!(state.read(cx).value(), "200");
            state.update(cx, |state, cx| state.set_value("154", window, cx));
            page.update(cx, |page, cx| page.commit_hold_time(window, cx));
            assert_eq!(mod_tap(&document, 0, cx).hold_time, 150);
            assert_eq!(state.read(cx).value(), "150");

            // Something that is not a number puts back the time the slot has.
            state.update(cx, |state, cx| state.set_value("", window, cx));
            page.update(cx, |page, cx| page.commit_hold_time(window, cx));
            assert_eq!(state.read(cx).value(), "150");
            assert_eq!(mod_tap(&document, 0, cx).tap, key("esc"));
            assert_eq!(mod_tap(&document, 0, cx).hold, key("lctrl"));
        });
    }

    #[gpui_kit::test]
    fn a_toggle_shows_its_key_and_undo_goes_back(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        let undo = if cx.update(|cx| cx.platform_info().is_mac()) {
            "cmd-z"
        } else {
            "ctrl-z"
        };
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| {
                page.edit(Edit::Kind(Kind::Toggle), cx);
                page.edit(Edit::ToggleKey(key("lshift")), cx);
            })
        });
        step(cx, window, |window, cx| {
            assert!(window.try_find("advanced-toggle-key").is_some());
            assert_eq!(
                slot(&document, 0, cx),
                Some(AdvancedKey::Toggle(Toggle { key: key("lshift") }))
            );
            assert!(Kbd::binding_for_action(&Undo, Some(CONTEXT), window).is_some());
            window.press(undo, cx);
        });
        step(cx, window, |window, cx| {
            assert_eq!(
                slot(&document, 0, cx),
                Some(AdvancedKey::Toggle(Toggle {
                    key: KeyAction::None
                }))
            );
            window.click("advanced-undo", cx);
        });
        cx.update(|cx| assert!(slot(&document, 0, cx).is_none()));
    }

    #[gpui_kit::test]
    fn a_dks_has_a_stage_menu_only_for_rows_with_a_key(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| {
                page.edit(Edit::Kind(Kind::Dks), cx);
                page.edit(Edit::RowKey(1, key("a")), cx);
            })
        });
        step(cx, window, |window, cx| {
            for row in 0..DKS_BINDINGS {
                assert!(window.try_find(("advanced-row-key", row)).is_some());
                let has_stages = window.try_find(("advanced-stage", row * 4)).is_some();
                assert_eq!(has_stages, row == 1, "{row}");
            }
            // The point of stage 1 pushes the one of stage 2 along.
            let state = page.read(cx).point_inputs[0].clone();
            state.update(cx, |state, cx| state.set_value("3.5", window, cx));
            page.update(cx, |page, cx| page.commit_point(0, window, cx));
            let points = dks(&document, 0, cx).points;
            assert_eq!((points[0].raw(), points[1].raw()), (35, 36));
        });
        step(cx, window, |_, cx| {
            let inputs = page.read(cx).point_inputs.clone();
            assert_eq!(inputs[0].read(cx).value(), "3.5");
            assert_eq!(inputs[1].read(cx).value(), "3.6");
        });
    }

    #[gpui_kit::test]
    fn each_slot_has_its_own_settings(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| page.edit(Edit::Kind(Kind::ModTap), cx))
        });
        step(cx, window, |window, cx| {
            window.click(("advanced-slot", 3usize), cx);
            assert_eq!(page.read(cx).selected, 3);
            page.update(cx, |page, cx| {
                page.edit(Edit::Kind(Kind::ModTap), cx);
                page.edit(Edit::HoldTime(500), cx);
            });
        });
        step(cx, window, |window, cx| {
            let state = page.read(cx).hold_time_input.clone();
            assert_eq!(state.read(cx).value(), "500");
            assert_eq!(mod_tap(&document, 0, cx).hold_time, 200);

            // A time typed but not taken yet is taken when another slot is shown, and the field
            // then shows that slot, even while it has focus.
            state.update(cx, |state, cx| {
                state.focus(window, cx);
                state.set_value("300", window, cx);
            });
            page.update(cx, |page, cx| page.select_slot(0, window, cx));
            assert_eq!(mod_tap(&document, 3, cx).hold_time, 300);
            assert_eq!(state.read(cx).value(), "200");

            // Undo shows the slot it changed back.
            page.update(cx, |page, cx| page.undo(&Undo, window, cx));
            assert_eq!(page.read(cx).selected, 3);
            assert_eq!(mod_tap(&document, 3, cx).hold_time, 500);
        });
    }

    #[gpui_kit::test]
    fn the_editor_names_the_keys_that_run_the_slot(cx: &mut TestAppContext) {
        let (_, page, _) = open(cx);
        cx.update(|cx| {
            let keymap = page.read(cx).keymap.read(cx).keymap().loaded().unwrap();
            assert_eq!(
                keymap.keys_running_advanced(0),
                [(Layer::Base, "caps".parse().unwrap())]
            );
            assert!(keymap.keys_running_advanced(1).is_empty());
        });
    }

    #[gpui_kit::test]
    fn the_keymap_page_can_tell_what_a_slot_does(cx: &mut TestAppContext) {
        let (window, page, document) = open(cx);
        step(cx, window, |_, cx| {
            page.update(cx, |page, cx| {
                page.edit(Edit::Kind(Kind::ModTap), cx);
                page.edit(Edit::Tap(key("esc")), cx);
                page.edit(Edit::Hold(key("lctrl")), cx);
            })
        });
        cx.update(|cx| {
            let document = document.read(cx);
            let used = describe(document, 0);
            assert!(used.contains("Esc") && used.contains("LCtrl"), "{used}");
            assert!(describe(document, 1).contains(kind_label(Kind::Empty).as_ref()));
        });
    }

    #[test]
    fn the_dks_table_fits_the_editor() {
        let row = ROW_KEY_WIDTH.0 + 4. * STAGE_WIDTH.0 + 4. * COLUMN_GAP.0;
        assert!(row <= editor_width().0, "{row} rem");
        assert!(KEY_WIDTH.0 * 2. + HOLD_TIME_WIDTH.0 + 2. <= editor_width().0);
    }
}
