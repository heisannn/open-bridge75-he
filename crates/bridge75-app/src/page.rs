//! Parts every page shares, so the pages line up with one another.

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, FontWeight, Hsla, IntoElement,
    ParentElement as _, Rems, RenderOnce, SharedString, Styled as _, Window, div, rems,
};

/// Space between the edge of a page and its content.
pub const INSET: Rems = rems(1.5);

/// Title at the top of a page, with a description when the page needs one.
#[derive(IntoElement)]
pub struct PageHeader {
    title: SharedString,
    description: Option<SharedString>,
}

impl PageHeader {
    pub fn new(title: impl Into<SharedString>) -> Self {
        PageHeader {
            title: title.into(),
            description: None,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }
}

impl RenderOnce for PageHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title),
            )
            .children(self.description.map(|description| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(description)
            }))
    }
}

/// A labeled control: the label above, the control below at the gap all pages use.
#[derive(IntoElement)]
pub struct Field {
    label: SharedString,
    /// Shown after the label in muted text, such as a note that keys differ.
    note: Option<SharedString>,
    /// Shown under the control in muted text: what the setting does, when its label can't say.
    description: Option<SharedString>,
    control: AnyElement,
}

impl Field {
    pub fn new(label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Field {
            label: label.into(),
            note: None,
            description: None,
            control: control.into_any_element(),
        }
    }

    pub fn note(mut self, note: Option<SharedString>) -> Self {
        self.note = note;
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }
}

impl RenderOnce for Field {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(div().font_weight(FontWeight::MEDIUM).child(self.label))
                    .children(
                        self.note
                            .map(|note| div().text_xs().text_color(muted).child(note)),
                    ),
            )
            .child(self.control)
            .children(
                self.description
                    .map(|description| div().text_xs().text_color(muted).child(description)),
            )
    }
}

/// A button that shows which of `options` is `current` and opens a menu of them. Picking one
/// calls `choose` on `owner`. `name` says what is chosen, for screen readers.
pub fn choice_button<V: 'static, T: Copy + PartialEq + 'static>(
    id: impl Into<ElementId>,
    width: Rems,
    name: SharedString,
    options: Vec<(T, SharedString)>,
    current: T,
    owner: &Entity<V>,
    choose: impl Fn(&mut V, T, &mut Context<V>) + Copy + 'static,
) -> AnyElement {
    let owner = owner.clone();
    let shown = options
        .iter()
        .find(|(value, _)| *value == current)
        .map(|(_, label)| label.clone())
        .unwrap_or_default();
    Button::new(id)
        .outline()
        .small()
        .w(width)
        .dropdown_caret(true)
        .label(shown.clone())
        .accessibility_label(SharedString::from(format!("{name}: {shown}")))
        .dropdown_menu(move |menu, window, _| {
            options.iter().fold(menu, |menu, (value, label)| {
                let value = *value;
                menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(value == current)
                        .on_click(window.listener_for(&owner, move |this: &mut V, _, _, cx| {
                            choose(this, value, cx)
                        })),
                )
            })
        })
        .into_any_element()
}

/// A message about a whole page, such as a failed write, with what can be done about it.
pub fn notice(
    icon: Option<(IconName, Hsla)>,
    message: SharedString,
    detail: Option<SharedString>,
    action: Option<Button>,
    cx: &App,
) -> Div {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .gap_2()
        .items_start()
        .child(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .when_some(icon, |this, (icon, color)| {
                            this.child(Icon::new(icon).small().text_color(color))
                        })
                        .child(message),
                )
                .when_some(detail, |this, detail| {
                    this.child(div().text_xs().text_color(muted).child(detail))
                }),
        )
        .children(action)
}
