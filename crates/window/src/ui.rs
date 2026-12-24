//! What the parts of the window are put together from.

use crate::look::Look;
use anyhow::Result;
use gpui::{prelude::*, px as unscaled, *};
use std::cell::Cell;

thread_local! {
    /// The size of the interface, where 1 is normal. There is one window, on one thread.
    static ZOOM: Cell<f32> = const { Cell::new(1.0) };
}

pub fn set_zoom(zoom: f32) {
    ZOOM.set(zoom);
}

/// A length on screen, at the size the user wants the interface to have. Everything uses this one
/// and not the toolkit's own.
pub fn px(length: f32) -> Pixels {
    unscaled(length * ZOOM.get())
}

/// Gives something a name: for screen readers, and for the tests, which find it by that.
pub trait Named: Sized {
    fn named(self, name: impl Into<SharedString>) -> Self;
}

impl Named for Stateful<Div> {
    fn named(self, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        let named = self.aria_label(name.clone());
        #[cfg(debug_assertions)]
        let named = named.children(drawn::mark(name));
        named
    }
}

/// Where everything with a name was drawn last. Only in a debug build, once it was asked for.
#[cfg(debug_assertions)]
pub mod drawn {
    use gpui::{prelude::*, *};
    use std::cell::RefCell;

    type Places = Vec<(SharedString, Bounds<Pixels>)>;
    thread_local! {
        static PLACES: RefCell<Option<Places>> = const { RefCell::new(None) };
    }

    /// Forgets everything and starts to take note.
    pub fn watch() {
        PLACES.set(Some(vec![]));
    }

    pub(crate) fn begin() {
        PLACES.with_borrow_mut(|places| places.iter_mut().for_each(Vec::clear));
    }

    pub fn find(name: &str) -> Vec<Bounds<Pixels>> {
        PLACES.with_borrow(|places| places.iter().flatten().filter(|(other, _)| other.as_ref() == name).map(|(_, place)| *place).collect())
    }

    pub fn names() -> Vec<SharedString> {
        PLACES.with_borrow(|places| places.iter().flatten().map(|(name, _)| name.clone()).collect())
    }

    pub(super) fn mark(name: SharedString) -> Option<AnyElement> {
        let watched = PLACES.with_borrow(Option::is_some);
        let note = move |place, _: &mut Window, _: &mut App| PLACES.with_borrow_mut(|places| places.iter_mut().for_each(|places| places.push((name.clone(), place))));
        watched.then(|| canvas(note, |_, (), _, _| ()).absolute().top_0().left_0().size_full().into_any_element())
    }
}

pub struct Icons;

macro_rules! icons {
    ($($name:literal)*) => { &[$(($name, include_bytes!(concat!("../icons/", $name, ".svg")).as_slice())),*] };
}
const ICONS: &[(&str, &[u8])] = icons!("branch" "caret" "check" "folder" "gear" "plus" "project" "spinner" "split-down" "split-right" "terminal" "x");

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, svg)| (*svg).into()))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg().path(name).size(px(size)).flex_none().text_color(color)
}

/// Something that lies above the rest of the window.
pub fn sheet(look: &Look) -> Div {
    div().bg(look.raised).text_color(look.text).border_1().border_color(look.strong_line).shadow_lg()
}

/// A small sheet with a line of text: what is dragged, or what a button does.
pub struct Slip(pub SharedString);

impl Render for Slip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<Look>();
        sheet(look).px(px(9.0)).py(px(4.0)).rounded(px(7.0)).font_family(".SystemUIFont").text_size(px(12.0)).child(self.0.clone())
    }
}

/// Says what something does while the pointer rests on it.
pub fn hint(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Slip(text.clone())).into()
}

/// Something that is worked with the mouse or with Tab, Enter and Space.
pub fn control(id: impl Into<ElementId>, role: Role, look: &Look) -> Stateful<Div> {
    let ring = look.soft_text;
    div().id(id).role(role).tab_index(0).border_1().border_color(transparent_black()).focus_visible(move |style| style.border_color(ring))
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, main: bool, look: &Look) -> Stateful<Div> {
    let label = label.into();
    let (hover, main_hover) = (look.hover, look.text.opacity(0.9));
    control(id, Role::Button, look)
        .named(label.clone())
        .h(px(30.0))
        .px(px(12.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .rounded(px(8.0))
        .map(|button| match main {
            true => button.bg(look.text).text_color(look.ground).font_weight(FontWeight::MEDIUM).hover(move |style| style.bg(main_hover)),
            false => button.bg(look.hover).hover(move |style| style.bg(hover.opacity(hover.a * 1.8))),
        })
        .child(label)
}

/// A button that is only a sign.
pub fn sign(id: impl Into<ElementId>, name: &'static str, does: impl Into<SharedString>, look: &Look) -> Stateful<Div> {
    let does = does.into();
    let hover = look.selected;
    div()
        .id(id)
        .role(Role::Button)
        .named(does.clone())
        .size(px(24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.0))
        .hover(move |style| style.bg(hover))
        .tooltip(hint(does))
        .child(icon(name, 12.0, look.soft_text))
}

pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, look: &Look) -> Stateful<Div> {
    control(id, Role::Switch, look)
        .named(label)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex_none()
        .w(px(38.0))
        .h(px(22.0))
        .p(px(2.0))
        .rounded_full()
        .flex()
        .bg(if on { look.accent } else { look.selected })
        .when(on, |switch| switch.justify_end())
        .child(div().size(px(16.0)).rounded_full().bg(if on { look.on_accent } else { look.soft_text }))
}

/// How a key is shown beside what it does.
pub fn key_cap(label: impl Into<SharedString>, look: &Look) -> Div {
    div()
        .flex_none()
        .px(px(5.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(look.strong_line)
        .text_size(px(11.0))
        .line_height(px(16.0))
        .text_color(look.soft_text)
        .child(label.into())
}
