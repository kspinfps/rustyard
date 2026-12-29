use super::{SEARCH, style};
use iced::advanced::widget::{Id, Operation, Tree, operation};
use iced::advanced::{Layout, layout, renderer::Headless, text, widget};
use iced::{Element, Rectangle, Size, Vector};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Once;

pub(super) const DIALOG: &str = "preview-dialog";

pub(crate) fn load_fonts() {
    static LOAD: Once = Once::new();
    LOAD.call_once(|| {
        let mut fonts = iced::advanced::graphics::text::font_system().write().unwrap();
        for font in style::FONTS {
            fonts.load_font(font.into());
        }
    });
}

pub(crate) fn software_renderer() -> iced::Renderer {
    renderer_for(style::UI)
}

pub(crate) fn renderer_for(font: iced::Font) -> iced::Renderer {
    load_fonts();
    let renderer = <iced::Renderer as Headless>::new(font, 16.0.into(), Some("tiny-skia"));
    iced::futures::executor::block_on(renderer).expect("a software renderer")
}

pub(crate) fn lay_out<M>(
    mut element: Element<'_, M>,
    room: Size,
    renderer: &iced::Renderer,
) -> (layout::Node, Vec<(String, Rectangle)>) {
    let mut tree = Tree::new(&element);
    let limits = layout::Limits::new(Size::ZERO, room);
    let node = element.as_widget_mut().layout(&mut tree, renderer, &limits);
    let mut geometry = Geometry::default();
    element
        .as_widget_mut()
        .operate(&mut tree, Layout::new(&node), renderer, &mut geometry);
    (node, geometry.labels.into_iter().map(|l| (l.text, l.bounds)).collect())
}

#[derive(Clone, Copy)]
struct Viewport {
    clip: Rectangle,
    offset: Vector,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            clip: Rectangle::with_size(Size::INFINITE),
            offset: Vector::ZERO,
        }
    }
}

struct Label {
    text: String,
    bounds: Rectangle,
    visible: Option<Rectangle>,
    clip: Rectangle,
    parents: Vec<Rectangle>,
}

#[derive(Default)]
pub(crate) struct Geometry {
    parents: Vec<Rectangle>,
    viewport: Viewport,
    nested: Option<Viewport>,
    labels: Vec<Label>,
    inputs: Vec<(bool, Rectangle)>,
    scrolls: Vec<Value>,
    scrolled: bool,
    measurements: HashMap<String, VecDeque<Size>>,
    warnings: Vec<Value>,
    foreground: (usize, usize, usize),
    container: Option<Rectangle>,
}

fn rect(b: Rectangle) -> [f32; 4] {
    [b.x, b.y, b.width, b.height]
}

fn unique(name: &str, hits: impl Iterator<Item = Rectangle>) -> Result<Rectangle, String> {
    let matches = hits.collect::<Vec<_>>();
    match matches.as_slice() {
        [bounds] => Ok(*bounds),
        _ => Err(format!(
            "expected one visible {name}, found {} at {matches:?}",
            matches.len()
        )),
    }
}

impl Geometry {
    pub(crate) fn from_tree(tree: &Tree, size: Size) -> Self {
        let mut geometry = Geometry::default();
        geometry.viewport.clip = Rectangle::with_size(size);
        geometry.measure(tree);
        geometry
    }

    fn measure(&mut self, tree: &Tree) {
        type Plain = widget::text::State<<iced::Renderer as text::Renderer>::Paragraph>;
        if let widget::tree::State::Some(state) = &tree.state
            && let Some(p) = state.downcast_ref::<Plain>()
        {
            self.measurements
                .entry(p.content().into())
                .or_default()
                .push_back(p.min_bounds());
        }
        for child in &tree.children {
            self.measure(child);
        }
    }

    pub(crate) fn locate(&self, label: &str, area: Rectangle) -> Result<Rectangle, String> {
        unique(
            &format!("label {label:?} in {area:?}"),
            self.labels[self.foreground.0..]
                .iter()
                .filter(|l| l.text == label)
                .filter_map(|l| l.visible)
                .filter(|b| b.is_within(&area)),
        )
    }

    pub(crate) fn target(
        &self,
        label: &str,
        occurrence: Option<u32>,
        parent: u8,
    ) -> Result<(Rectangle, Rectangle), String> {
        let matches: Vec<_> = self.labels[self.foreground.0..]
            .iter()
            .filter(|l| l.text == label)
            .collect();
        let hit = match (matches.as_slice(), occurrence) {
            ([only], None) => Some(*only),
            (_, Some(n)) if n > 0 => matches.get(n as usize - 1).copied(),
            _ => None,
        };
        let Some(hit) = hit else {
            if matches.is_empty() {
                return Err(format!(
                    "capture {label:?}: found 0 matching labels on the active screen"
                ));
            }
            let areas = matches.iter().map(|l| rect(l.bounds)).collect::<Vec<_>>();
            return Err(format!(
                "capture {label:?}: found {} at {areas:?}. Use --occurrence between 1 and {}",
                matches.len(),
                matches.len()
            ));
        };
        let bounds = std::iter::once(&hit.bounds)
            .chain(hit.parents.iter().rev())
            .nth(usize::from(parent))
            .ok_or_else(|| format!("{label:?} has only {} parent containers", hit.parents.len()))?;
        Ok((*bounds, hit.clip))
    }

    pub(crate) fn input(&self) -> Result<Rectangle, String> {
        unique(
            "search input",
            self.inputs.iter().filter(|(search, _)| *search).map(|(_, b)| *b),
        )
    }

    pub(crate) fn actions(&self, mut clickable: impl FnMut(iced::Point) -> bool) -> Vec<Value> {
        self.labels[self.foreground.0..]
            .iter()
            .filter_map(|label| {
                let at = label.visible?.center();
                clickable(at).then(|| json!({"label":label.text, "point":[at.x,at.y]}))
            })
            .collect()
    }

    pub(crate) fn scrolled(&self) -> bool {
        self.scrolled
    }

    pub(crate) fn json(&self) -> Value {
        self.json_from((0, 0, 0))
    }

    pub(crate) fn foreground_json(&self) -> Option<Value> {
        (self.foreground != (0, 0, 0)).then(|| self.json_from(self.foreground))
    }

    fn json_from(&self, (labels, scrolls, warnings): (usize, usize, usize)) -> Value {
        let texts: Vec<_> = self.labels[labels..]
            .iter()
            .filter_map(|l| Some(json!({"text": l.text, "bounds": rect(l.bounds), "visible": rect(l.visible?)})))
            .collect();
        let inputs: Vec<_> = self
            .inputs
            .iter()
            .map(|&(search, b)| json!({"search": search, "visible": rect(b)}))
            .collect();
        json!({"texts": texts, "inputs": inputs, "scrolls": &self.scrolls[scrolls..], "warnings": &self.warnings[warnings..]})
    }
}

impl Operation for Geometry {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let depth = self.parents.len();
        self.parents.extend(self.container.take());
        let previous = self.viewport;
        if let Some(viewport) = self.nested.take() {
            self.viewport = viewport;
        }
        operate(self);
        self.parents.truncate(depth);
        self.viewport = previous;
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn operation::Scrollable,
    ) {
        let bounds = bounds - self.viewport.offset;
        let visible = bounds.intersection(&self.viewport.clip);
        if let Some(clip) = visible {
            self.scrolled |= translation.y > 0.0;
            self.scrolls.push(json!({
                "bounds": rect(bounds), "visible": rect(clip),
                "content": [content.width, content.height], "offset": [translation.x, translation.y]
            }));
        }
        self.nested = Some(Viewport {
            clip: visible.unwrap_or_default(),
            offset: self.viewport.offset + translation,
        });
    }

    fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, _: &mut dyn operation::TextInput) {
        if let Some(visible) = (bounds - self.viewport.offset).intersection(&self.viewport.clip) {
            self.inputs.push((id == Some(&Id::new(SEARCH)), visible));
        }
    }

    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
        let bounds = bounds - self.viewport.offset;
        let visible = bounds.intersection(&self.viewport.clip);
        if let Some(size) = self.measurements.get_mut(text).and_then(VecDeque::pop_front)
            && visible.is_some()
            && (size.width > bounds.width + 0.5 || size.height > bounds.height + 0.5)
        {
            self.warnings.push(json!({
                "kind": "text-overflow", "text": text, "bounds": rect(bounds), "required": [size.width, size.height]
            }));
        }
        self.labels.push(Label {
            text: text.into(),
            bounds,
            visible,
            clip: self.viewport.clip,
            parents: self.parents.clone(),
        });
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(DIALOG)) {
            self.foreground = (self.labels.len(), self.scrolls.len(), self.warnings.len());
        }
        self.container = Some(bounds - self.viewport.offset);
    }
}

#[test]
fn a_label_must_be_unique_in_the_requested_area() {
    let mut geometry = Geometry::default();
    let top = Rectangle::with_size(Size::new(80.0, 20.0));
    let below = top + Vector::new(0.0, 30.0);
    geometry.text(None, top, "Open");
    geometry.text(None, below, "Open");
    let both = Rectangle::with_size(Size::new(80.0, 50.0));
    assert!(geometry.locate("Missing", both).unwrap_err().contains("found 0"));
    assert!(geometry.locate("Open", both).unwrap_err().contains("found 2"));
    assert_eq!(geometry.locate("Open", below), Ok(below));
}

#[test]
fn search_uses_its_id_when_another_input_is_visible() {
    use iced::widget::{column, text_input};

    let renderer = software_renderer();
    let size = Size::new(360.0, 120.0);
    let mut view: Element<'_, ()> = column![text_input("", "").id("other"), text_input("", "").id(SEARCH)].into();
    let mut tree = Tree::new(&view);
    let widget = view.as_widget_mut();
    let node = widget.layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    let mut geometry = Geometry::from_tree(&tree, size);
    widget.operate(&mut tree, Layout::new(&node), &renderer, &mut geometry);
    assert_eq!(geometry.inputs.len(), 2);
    assert_eq!(geometry.input().unwrap(), node.children()[1].bounds());
}

#[test]
fn a_narrow_button_reports_the_actual_paragraph_overflow() {
    let renderer = software_renderer();
    let size = Size::new(360.0, 80.0);
    for (width, expected) in [(45, 1), (300, 0)] {
        let label = iced::widget::text("Install").wrapping(text::Wrapping::None);
        let mut button: Element<'_, ()> = iced::widget::button(label).width(width).into();
        let mut tree = Tree::new(&button);
        let widget = button.as_widget_mut();
        let node = widget.layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let mut geometry = Geometry::from_tree(&tree, size);
        widget.operate(&mut tree, Layout::new(&node), &renderer, &mut geometry);
        assert_eq!(geometry.warnings.len(), expected, "{}", geometry.json());
    }
}

#[test]
fn a_dialog_excludes_background_labels_from_layout_and_interaction() {
    let mut geometry = Geometry::default();
    let bounds = Rectangle::with_size(Size::new(80.0, 20.0));
    geometry.text(None, bounds, "Behind");
    geometry.warnings.push(json!({"text":"Behind"}));
    geometry.scrolls.push(json!({"offscreen":true}));
    assert!(geometry.foreground_json().is_none());
    geometry.container(Some(&Id::new(DIALOG)), bounds);
    geometry.text(None, bounds, "In front");
    assert!(geometry.locate("Behind", bounds).is_err());
    assert_eq!(geometry.locate("In front", bounds), Ok(bounds));
    let actions = geometry.actions(|_| true);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0]["label"], "In front");
    let front = geometry.foreground_json().unwrap();
    assert_eq!(front["texts"].as_array().unwrap().len(), 1);
    assert_eq!(front["texts"][0]["text"], "In front");
    assert_eq!(front["warnings"], json!([]));
    assert_eq!(front["scrolls"], json!([]));
    assert_eq!(geometry.json()["texts"].as_array().unwrap().len(), 2);
}

#[test]
fn scrolling_clips_text_and_leaves_siblings_in_place() {
    use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, scroll_to};
    use iced::widget::{column, scrollable, text};

    let renderer = software_renderer();
    let size = Size::new(240.0, 160.0);
    let rows = column![
        text("first").height(40),
        text("second").height(40),
        text("third").height(40)
    ];
    let mut view: Element<'_, ()> = column![scrollable(rows).height(60).id("list"), text("footer")].into();
    let mut tree = Tree::new(&view);
    let widget = view.as_widget_mut();
    let node = widget.layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    let mut scroll = scroll_to::<()>(Id::new("list"), AbsoluteOffset { x: None, y: Some(50.0) });
    widget.operate(&mut tree, Layout::new(&node), &renderer, &mut scroll);
    let mut geometry = Geometry::from_tree(&tree, size);
    widget.operate(&mut tree, Layout::new(&node), &renderer, &mut geometry);
    let area = Rectangle::with_size(size);
    assert!(geometry.locate("first", area).is_err());
    let second = geometry.locate("second", area).unwrap();
    assert_eq!((second.y, second.height), (0.0, 30.0));
    assert_eq!(geometry.locate("third", area).unwrap().y, 30.0);
    assert_eq!(geometry.locate("footer", area).unwrap().y, 60.0);
    assert!(geometry.warnings.is_empty());
    let (label, clip) = geometry.target("first", None, 0).unwrap();
    assert_eq!((label.y, clip.y, clip.height), (-50., 0., 60.));
}

#[test]
fn capture_requires_one_label_and_respects_the_dialog_and_parent() {
    let mut geometry = Geometry::default();
    let widget = Rectangle::with_size(Size::new(100., 40.));
    let label = Rectangle::with_size(Size::new(80., 20.));
    let second = label + Vector::new(0., 42.);
    geometry.text(None, label, "Cancel");
    geometry.text(None, label, "Background");
    geometry.container(Some(&Id::new(DIALOG)), widget);
    geometry.traverse(&mut |op| op.text(None, label, "Cancel"));
    assert!(geometry.target("Background", None, 0).is_err());
    assert_eq!(geometry.target("Cancel", None, 1).unwrap().0, widget);
    assert!(geometry.target("Cancel", None, 2).is_err());
    geometry.text(None, second, "Cancel");
    assert!(geometry.target("Cancel", None, 0).is_err());
    assert_eq!(geometry.target("Cancel", Some(2), 0).unwrap().0, second);
    assert!(geometry.target("Cancel", Some(2), 1).is_err());
    assert!(geometry.target("Cancel", Some(3), 0).is_err());
}
