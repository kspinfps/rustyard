use super::*;
use iced::advanced::widget::{Id, Operation, operate, operation};
use iced::widget::{column, pin};
use iced::{Rectangle, Vector};

const PICKER: &str = "language-picker";
const INPUT: &str = "language-search";
const LIST: &str = "language-options";
const ROW: f32 = 31.0;
const VISIBLE: usize = 6;

#[derive(Debug, Clone)]
pub(super) enum Action {
    Open,
    Show(Rectangle),
    Filter(String),
    Up,
    Down,
    Close,
}

pub(super) struct Menu {
    anchor: Rectangle,
    query: String,
    highlighted: usize,
}

#[derive(Default)]
struct FindPicker {
    scroll: Vector,
    bounds: Option<Rectangle>,
}

impl Operation<Rectangle> for FindPicker {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<Rectangle>)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        _: Rectangle,
        _: Rectangle,
        offset: Vector,
        _: &mut dyn operation::Scrollable,
    ) {
        if id == Some(&Id::new(PAGE_SCROLL)) {
            self.scroll = offset;
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(PICKER)) {
            self.bounds = Some(bounds - self.scroll);
        }
    }

    fn finish(&self) -> operation::Outcome<Rectangle> {
        self.bounds.map_or(operation::Outcome::None, operation::Outcome::Some)
    }
}

pub(super) fn shortcut(event: iced::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    if matches!(event, iced::Event::Window(iced::window::Event::Unfocused)) {
        return Some(Message::LanguageMenu(Action::Close));
    }
    let iced::Event::Keyboard(Event::KeyPressed {
        key: Key::Named(key), ..
    }) = event
    else {
        return None;
    };
    Some(Message::LanguageMenu(match key {
        Named::Escape | Named::Tab => Action::Close,
        Named::ArrowUp => Action::Up,
        Named::ArrowDown => Action::Down,
        _ => return None,
    }))
}

fn matching_choices(t: I18n, query: &str) -> Vec<LanguageChoice> {
    let query = query.trim().to_lowercase();
    let tag = LanguageChoice::from_key(&query);
    LanguageChoice::ALL
        .into_iter()
        .filter(|&choice| {
            tag == Some(choice)
                || t.language_choice(choice).to_lowercase().contains(&query)
                || (choice != LanguageChoice::System
                    && choice.resolve(t.locale()).code().to_lowercase().contains(&query))
        })
        .collect()
}

fn label(t: I18n, choice: LanguageChoice) -> text::Text<'static> {
    text(t.language_choice(choice))
        .font(style::ui_font(choice.resolve(t.locale())))
        .size(13.5)
        .width(FILL)
}

pub(super) fn picker(t: I18n, choice: LanguageChoice) -> Element<'static, Message> {
    let content = row![label(t, choice), pixels::glyph(pixels::CHEVRON_DOWN, 1.5)]
        .spacing(10)
        .align_y(Alignment::Center);
    container(
        button(content)
            .width(220)
            .padding([8, 12])
            .style(style::secondary)
            .on_press(Message::LanguageMenu(Action::Open)),
    )
    .id(PICKER)
    .into()
}

impl Rustyard {
    pub(super) fn update_language_menu(&mut self, action: Action) -> Task<Message> {
        let t = self.t();
        match action {
            Action::Open => return operate(FindPicker::default()).map(|r| Message::LanguageMenu(Action::Show(r))),
            Action::Show(anchor) => {
                if self.page != Page::Settings || self.modal() || self.detail.is_some() {
                    return Task::none();
                }
                let highlighted = LanguageChoice::ALL
                    .iter()
                    .position(|&c| c == self.config.language)
                    .unwrap_or_default();
                self.language_menu = Some(Menu {
                    anchor,
                    query: String::new(),
                    highlighted,
                });
                return Task::batch([iced::widget::operation::focus(INPUT), reveal(highlighted)]);
            }
            Action::Close => self.language_menu = None,
            Action::Filter(query) => {
                if let Some(menu) = &mut self.language_menu {
                    menu.query = query;
                    menu.highlighted = 0;
                    return reveal(0);
                }
            }
            Action::Up | Action::Down => {
                if let Some(menu) = &mut self.language_menu {
                    menu.move_highlight(t, matches!(action, Action::Up));
                    return reveal(menu.highlighted);
                }
            }
        }
        Task::none()
    }
}

fn reveal(index: usize) -> Task<Message> {
    let y = index.saturating_sub(VISIBLE - 1) as f32 * ROW;
    iced::widget::operation::scroll_to(LIST, iced::widget::operation::AbsoluteOffset { x: 0.0, y })
}

impl Menu {
    fn move_highlight(&mut self, t: I18n, up: bool) {
        let len = matching_choices(t, &self.query).len();
        if len > 0 {
            let step = if up { len - 1 } else { 1 };
            self.highlighted = (self.highlighted + step) % len;
        }
    }

    pub(super) fn view(&self, t: I18n, selected: LanguageChoice) -> Element<'_, Message> {
        let choices = matching_choices(t, &self.query);
        let search = text_input(t.settings_lang_search(), &self.query)
            .id(INPUT)
            .on_input(|s| Message::LanguageMenu(Action::Filter(s)))
            .on_submit_maybe(choices.get(self.highlighted).copied().map(Message::SetLanguage))
            .font(t.ui_font())
            .size(13.5)
            .padding([7, 10])
            .style(style::search);
        let mut rows = column![];
        if choices.is_empty() {
            rows = rows.push(
                container(muted(t, t.settings_lang_no_results()).size(13))
                    .center_x(FILL)
                    .center_y(ROW),
            );
        }
        for (i, choice) in choices.into_iter().enumerate() {
            let code = (choice != LanguageChoice::System)
                .then(|| faint(t, choice.resolve(t.locale()).code()).font(style::MONO).size(11));
            let tick = (choice == selected).then(|| text("✓").font(t.semibold_font()).size(13).color(style::ORANGE));
            let item = row![label(t, choice), code, tick].align_y(Alignment::Center).spacing(8);
            rows = rows.push(
                button(container(item).center_y(ROW))
                    .width(FILL)
                    .padding([0, 10])
                    .style(style::side_link(i == self.highlighted))
                    .on_press(Message::SetLanguage(choice)),
            );
        }
        let options = container(scrolled(rows).id(LIST)).max_height(ROW * VISIBLE as f32);
        let panel = container(column![search, options].spacing(5))
            .width(self.anchor.width)
            .padding(6)
            .style(style::hint);
        #[cfg(test)]
        let panel = panel.id(visual::DIALOG);
        let close = Message::LanguageMenu(Action::Close);
        let outside = mouse_area(Space::new().width(FILL).height(FILL))
            .interaction(mouse::Interaction::Idle)
            .on_press(close.clone())
            .on_right_press(close.clone())
            .on_scroll(move |_| close.clone());
        let popup = pin(opaque(mouse_area(panel).on_scroll(|_| Message::Nothing)))
            .x(self.anchor.x)
            .y(self.anchor.y + self.anchor.height + 4.);
        stack![outside, popup].into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_accepts_native_names_and_locale_tags_across_ui_languages() {
        for locale in Locale::ALL {
            let t = I18n::new(locale);
            assert_eq!(matching_choices(t, "  "), LanguageChoice::ALL);
            assert_eq!(matching_choices(t, t.settings_lang_system()), [LanguageChoice::System]);
            for (query, expected) in [
                ("  РУс ", LanguageChoice::Ru),
                ("本語", LanguageChoice::Ja),
                ("简体", LanguageChoice::ZhCn),
                ("GLI", LanguageChoice::En),
                ("zh_CN.UTF-8", LanguageChoice::ZhCn),
                ("ru-RU", LanguageChoice::Ru),
                ("türk", LanguageChoice::Tr),
                ("tr-TR", LanguageChoice::Tr),
            ] {
                assert_eq!(matching_choices(t, query), [expected], "{locale:?} {query}");
            }
            assert!(matching_choices(t, "zz-ZZ").is_empty());
        }
    }

    #[test]
    fn arrows_wrap_within_the_filtered_results_and_allow_an_empty_list() {
        let mut menu = Menu {
            anchor: Rectangle::default(),
            query: String::new(),
            highlighted: 0,
        };
        menu.move_highlight(I18n::en(), true);
        assert_eq!(menu.highlighted, LanguageChoice::ALL.len() - 1);
        menu.move_highlight(I18n::en(), false);
        assert_eq!(menu.highlighted, 0);
        for query in ["日本", "zz-ZZ"] {
            menu.query = query.into();
            menu.move_highlight(I18n::en(), false);
            assert_eq!(menu.highlighted, 0);
        }
    }
}
