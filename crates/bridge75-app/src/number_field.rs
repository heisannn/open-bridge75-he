//! A field for a number, stepped by its buttons or the up and down keys.
//!
//! This stands in for `NumberInput` of GPUI Kit (0.8.1 and 0.9.0), whose frame and editor both
//! track the focus of one `InputState`. While assistive technology is connected, both report
//! the focus in the same frame, and GPUI panics on that in debug builds.

use gpui_kit::base::{Button, Decrement, Increment, StepAction, step_value};
use gpui_kit::component::input::{Input, InputState, MaskPattern};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Entity, Hsla, InteractiveElement as _, IntoElement, KeyBinding,
    ParentElement as _, Rems, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, TextAlign, Window, div,
};
use rust_i18n::t;

/// Key context of the field.
const CONTEXT: &str = "NumberField";

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Increment, Some(CONTEXT)),
        KeyBinding::new("down", Decrement, Some(CONTEXT)),
    ]);
}

/// The numbers a field takes.
#[derive(Clone, Copy)]
pub struct NumberRange {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl NumberRange {
    /// The state of a field for these numbers. It holds them to the range when it loses focus.
    pub fn state(self, window: &mut Window, cx: &mut Context<InputState>) -> InputState {
        InputState::new(window, cx)
            .mask_pattern(MaskPattern::Number {
                separator: None,
                fraction: None,
            })
            .min(self.min)
            .max(self.max)
    }

    /// Moves the number in `state` one step and moves focus there, as typing would.
    fn apply(
        self,
        state: &Entity<InputState>,
        action: StepAction,
        window: &mut Window,
        cx: &mut App,
    ) {
        state.update(cx, |state, cx| {
            state.focus(window, cx);
            let value = step_value(
                &state.value(),
                action,
                self.step,
                Some(self.min),
                Some(self.max),
            );
            if let Some(value) = value {
                state.set_value(value, window, cx);
            }
        });
    }
}

/// Shows and edits the number in `state`, which [`NumberRange::state`] made.
#[derive(IntoElement)]
pub struct NumberField {
    state: Entity<InputState>,
    range: NumberRange,
    width: Rems,
    name: SharedString,
    unit: SharedString,
}

impl NumberField {
    /// `name` says what the number is, for screen readers. `unit` is shown after the number,
    /// unless it is empty.
    pub fn new(
        state: &Entity<InputState>,
        range: NumberRange,
        width: Rems,
        name: impl Into<SharedString>,
        unit: impl Into<SharedString>,
    ) -> Self {
        NumberField {
            state: state.clone(),
            range,
            width,
            name: name.into(),
            unit: unit.into(),
        }
    }

    /// A button that takes one step. It takes no focus, so pressing it does not leave the field
    /// and write the number.
    fn step_button(&self, action: StepAction, cx: &App) -> Button {
        let (id, name, icon) = match action {
            StepAction::Decrement => (
                "number-field-decrease",
                t!("number_field.decrease"),
                IconName::Minus,
            ),
            StepAction::Increment => (
                "number-field-increase",
                t!("number_field.increase"),
                IconName::Plus,
            ),
        };
        let hover: Hsla = cx.theme().input.opacity(0.4);
        let active: Hsla = cx.theme().input.opacity(0.6);
        let (state, range) = (self.state.clone(), self.range);
        Button::new((id, self.state.entity_id()))
            .focusable(false)
            .accessibility_label(SharedString::from(name))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size_5()
            .rounded(cx.theme().radius)
            .text_color(cx.theme().secondary_foreground)
            .hover(move |this| this.bg(hover))
            .active(move |this| this.bg(active))
            .child(Icon::new(icon).xsmall())
            .on_click(move |_, window, cx| range.apply(&state, action, window, cx))
    }
}

impl RenderOnce for NumberField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let decrease = self.step_button(StepAction::Decrement, cx);
        let increase = self.step_button(StepAction::Increment, cx);
        let input = Input::new(&self.state)
            .small()
            .aria_label(self.name)
            .text_align(TextAlign::Center)
            .prefix(decrease)
            .suffix(
                h_flex()
                    .gap_1()
                    .when(!self.unit.is_empty(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(self.unit),
                        )
                    })
                    .child(increase),
            );
        let (up, down) = (self.state.clone(), self.state);
        let range = self.range;
        div()
            .flex_none()
            .w(self.width)
            .key_context(CONTEXT)
            .on_action(move |_: &Increment, window, cx| {
                range.apply(&up, StepAction::Increment, window, cx)
            })
            .on_action(move |_: &Decrement, window, cx| {
                range.apply(&down, StepAction::Decrement, window, cx)
            })
            .child(input)
    }
}
