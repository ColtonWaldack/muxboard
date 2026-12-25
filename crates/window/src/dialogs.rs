//! What lies over the window until it is dealt with: questions, the palette, the settings and the
//! dialogs for worktrees.

use crate::board::Board;
use crate::palette::Palette;
use crate::settings::SettingsPage;
use crate::ui::{button, control, icon, px, sheet, Named};
use crate::worktrees::{Approval, WorktreeForm};
use gpui::{prelude::*, *};
use std::rc::Rc;

pub enum Dialog {
    Palette(Palette),
    Settings(Box<SettingsPage>),
    Worktree(Box<WorktreeForm>),
    Approval(Box<Approval>),
}

impl Dialog {
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<Board>) {
        match self {
            Dialog::Palette(palette) => palette.field.update(cx, |field, cx| field.take_focus(window, cx)),
            Dialog::Settings(page) => page.focus.focus(window, cx),
            Dialog::Worktree(form) => form.branch.update(cx, |field, cx| field.take_focus(window, cx)),
            Dialog::Approval(approval) => approval.refuse.focus(window, cx),
        }
    }
}

type Answered = Box<dyn FnOnce(&mut Board, Option<usize>, &mut Window, &mut Context<Board>)>;

pub struct Question {
    pub title: SharedString,
    pub body: SharedString,
    pub buttons: Vec<SharedString>,
    /// The last button, which has the keyboard at first.
    pub(crate) main: FocusHandle,
    answered: Option<Answered>,
}

impl Board {
    /// Asks a question. The answer is the number of the button, or None for Escape.
    pub fn ask(
        &mut self, title: impl Into<SharedString>, body: impl Into<SharedString>, buttons: &[&str], window: &mut Window, cx: &mut Context<Self>,
        answered: impl FnOnce(&mut Board, Option<usize>, &mut Window, &mut Context<Board>) + 'static,
    ) {
        self.menu = None;
        self.question = Some(Question {
            title: title.into(),
            body: body.into(),
            buttons: buttons.iter().map(|label| SharedString::from(label.to_string())).collect(),
            main: cx.focus_handle().tab_stop(true).tab_index(0),
            answered: Some(Box::new(answered)),
        });
        self.settle_focus(window, cx);
    }

    pub fn answer(&mut self, answer: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(answered) = self.question.take().and_then(|question| question.answered) else { return };
        self.settle_focus(window, cx);
        answered(self, answer, window, cx);
    }

    pub(crate) fn show(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        (self.menu, self.choosing, self.renaming) = (None, None, None);
        self.dialog = Some(dialog);
        self.settle_focus(window, cx);
    }

    pub fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing = None;
        self.save_fields(window, cx);
        if self.dialog.take().is_some() {
            self.settle_focus(window, cx);
        }
    }

    /// Keys that the part of a dialog with the keyboard has no use for.
    pub(crate) fn dialog_key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.notify();
        let key = stroke.key.as_str();
        let back = stroke.modifiers.shift || key == "up" || key == "left";
        if self.question.is_some() {
            return match key {
                "escape" => self.answer(None, window, cx),
                "tab" | "left" | "right" => self.step_focus(back, window, cx),
                _ => {}
            };
        }
        if self.choosing.is_some() {
            return match key {
                "escape" => self.close_choices(window, cx),
                "tab" | "up" | "down" => {
                    self.step_focus(back, window, cx);
                    if !self.list.contains_focused(window, cx) {
                        self.step_focus(!back, window, cx); // It ends where the list does.
                    }
                }
                _ => {}
            };
        }
        let listening = matches!(&self.dialog, Some(Dialog::Settings(page)) if page.listening.is_some());
        if listening {
            return self.new_key(stroke, window, cx);
        }
        if self.branch_key(stroke, window, cx) {
            return;
        }
        match (key, &mut self.dialog) {
            ("escape", _) => self.dismiss(window, cx),
            ("up" | "down", Some(Dialog::Palette(palette))) => palette.step(if back { -1 } else { 1 }),
            ("tab", _) => self.step_focus(back, window, cx),
            _ => {}
        }
    }

    fn step_focus(&self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
    }

    /// Closes the dialog without doing anything.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.dialog.take() {
            Some(Dialog::Approval(approval)) => self.approved(*approval, None, window, cx),
            dialog => {
                self.dialog = dialog;
                self.close_dialog(window, cx);
            }
        }
    }

    /// The dialog that is open, above everything else. A question takes the place of the dialog
    /// that it is about.
    pub(crate) fn over(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look.clone();
        let palette = self.question.is_none() && matches!(self.dialog, Some(Dialog::Palette(_)));
        let dialog = if let Some(question) = &self.question {
            self.draw_question(question, cx)
        } else {
            match self.dialog.as_ref()? {
                Dialog::Palette(palette) => self.draw_palette(palette, cx),
                Dialog::Settings(page) => self.draw_settings(page, window, cx),
                Dialog::Worktree(form) => self.draw_worktree(form, cx),
                Dialog::Approval(approval) => self.draw_approval(approval, cx),
            }
        };
        Some(
            deferred(
                div()
                    .id("scrim")
                    .role(Role::Dialog)
                    .occlude()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .map(|over| if palette { over.pt(px(90.0)) } else { over.justify_center() })
                    .bg(look.scrim)
                    .on_mouse_down(MouseButton::Left, cx.listener(|board, _, window, cx| {
                        // Beside the dialog. A question wants an answer.
                        if board.question.is_none() && !matches!(board.dialog, Some(Dialog::Worktree(_))) {
                            board.dismiss(window, cx);
                        }
                        cx.stop_propagation();
                    }))
                    .child(div().max_w_full().max_h_full().min_h_0().flex().flex_col().occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(dialog)),
            )
            .priority(2)
            .into_any_element(),
        )
    }

    pub(crate) fn dialog_frame(&self, width: f32) -> Div {
        sheet(&self.look).w(px(width)).max_w_full().max_h_full().p(px(20.0)).rounded(px(14.0)).flex().flex_col()
    }

    pub(crate) fn dialog_title(&self, title: impl Into<SharedString>) -> impl IntoElement {
        let title = title.into();
        div().id("dialog-title").role(Role::Heading).named(title.clone()).flex_none().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).child(title)
    }

    fn draw_question(&self, question: &Question, cx: &mut Context<Self>) -> AnyElement {
        let look = &self.look;
        let last = question.buttons.len() - 1;
        let buttons = question.buttons.iter().enumerate().map(|(at, label)| {
            let drawn = button(("answer", at), label.clone(), at == last, look).on_click(cx.listener(move |board, _, window, cx| board.answer(Some(at), window, cx)));
            if at == last { drawn.track_focus(&question.main) } else { drawn }
        });
        self.dialog_frame(420.0)
            .child(self.dialog_title(question.title.clone()))
            .child(div().id("question-body").mt(px(8.0)).min_h_0().overflow_y_scroll().text_color(look.soft_text).children(
                question.body.lines().map(|line| div().min_h(px(18.0)).child(line.to_string())).collect::<Vec<_>>(),
            ))
            .child(div().flex_none().mt(px(20.0)).flex().justify_end().gap(px(8.0)).children(buttons))
            .into_any_element()
    }

    /// A button that shows what is chosen and opens the list of choices.
    pub(crate) fn choice_of(
        &self, id: &'static str, label: &'static str, choices: Vec<SharedString>, chosen: Option<usize>, cx: &mut Context<Self>,
        choose: impl Fn(&mut Board, usize, &mut Window, &mut Context<Board>) + 'static,
    ) -> AnyElement {
        let look = &self.look;
        let shown = chosen.and_then(|at| choices.get(at).cloned()).unwrap_or_default();
        let open = self.choosing == Some(id);
        let list = self.choices(id, choices, chosen, cx, choose);
        let hover = look.soft_text;
        div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(
                control(id, Role::ComboBox, look)
                    .named(label)
                    .aria_value(shown.clone())
                    .aria_expanded(open)
                    .h(px(30.0))
                    .px(px(9.0))
                    .rounded(px(8.0))
                    .bg(look.ground)
                    .border_color(look.strong_line)
                    .hover(move |style| style.border_color(hover))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(cx.listener(move |board, _, window, cx| if open { board.close_choices(window, cx) } else { board.open_choices(id, window, cx) }))
                    .child(div().flex_1().min_w_0().truncate().child(shown))
                    .child(icon("caret", 10.0, look.faint_text)),
            )
            .children(list)
            .into_any_element()
    }

    pub(crate) fn open_choices(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing = Some(id);
        self.opener = window.focused(cx);
        self.first_choice.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn close_choices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.choosing.take().is_some() {
            match self.opener.take() {
                Some(opener) => opener.focus(window, cx),
                None => self.settle_focus(window, cx),
            }
            cx.notify();
        }
    }

    /// The list of choices while it is open. It belongs below what opens it.
    pub(crate) fn choices(
        &self, id: &'static str, choices: Vec<SharedString>, chosen: Option<usize>, cx: &mut Context<Self>,
        choose: impl Fn(&mut Board, usize, &mut Window, &mut Context<Board>) + 'static,
    ) -> Option<AnyElement> {
        if self.choosing != Some(id) {
            return None;
        }
        let look = &self.look;
        let choose = Rc::new(choose);
        let mut lines = vec![];
        for (at, name) in choices.into_iter().enumerate() {
            let (choose, hover) = (choose.clone(), look.selected);
            let line = control((id, at), Role::ListBoxOption, look)
                .named(name.clone())
                .aria_selected(chosen == Some(at))
                .flex_none()
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |board, _, window, cx| {
                    board.close_choices(window, cx);
                    choose(board, at, window, cx);
                    cx.notify();
                }))
                .child(div().size(px(12.0)).flex_none().children((chosen == Some(at)).then(|| icon("check", 12.0, look.text))))
                .child(div().min_w_0().truncate().child(name));
            lines.push(if at == chosen.unwrap_or(0) { line.track_focus(&self.first_choice) } else { line });
        }
        let list = sheet(look)
            .id("choices")
            .role(Role::ListBox)
            .track_focus(&self.list)
            .occlude()
            .min_w(px(200.0))
            .max_w(px(360.0))
            .max_h(px(300.0))
            .overflow_y_scroll()
            .p(px(5.0))
            .rounded(px(11.0))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // When the button is let go, so that a click on what opened it closes it as well.
            .on_mouse_up_out(MouseButton::Left, cx.listener(|board, _, window, cx| board.close_choices(window, cx)))
            .children(lines);
        let list = deferred(anchored().snap_to_window_with_margin(px(8.0)).child(div().pt(px(4.0)).child(list))).priority(3);
        Some(div().h(Pixels::ZERO).child(list).into_any_element())
    }
}
