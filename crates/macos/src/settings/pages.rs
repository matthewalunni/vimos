//! The Hint, Scroll, Visual and Grid pages: each mode's hotkey and keys, built from
//! `vimos_core::page_model`. A change is checked for clashes against the file as it is
//! now, then saved as one `Edit`.
use super::recorder::{RecorderEvent, RecorderField, RecorderKind};
use super::{SettingsHost, fill_width, page_stack};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSColor, NSFont, NSLayoutAttribute, NSStackView, NSStackViewGravity, NSTextAlignment,
    NSTextField, NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use std::rc::{Rc, Weak};
use vimos_core::{
    Config, ConfigDoc, Edit, PageId, Row, RowKind, clash_note, clashes_after, current_value,
    edit_for, page_model, page_warnings, parse_number, restore_clashes, restore_defaults,
    restore_note,
};

const FIELD_WIDTH: f64 = 140.0;
const CELL_WIDTH: f64 = 44.0;

/// What a row on the page sets.
enum What {
    Hotkey { name: &'static str, id: u32 },
    Setting(Row),
}

enum Control {
    Recorder(Retained<RecorderField>),
    Text(Retained<NSTextField>),
}

struct RowUi {
    what: What,
    control: Control,
    /// The line under the row: a clash, a failed save, or a hint while recording.
    note: Retained<NSTextField>,
}

struct State {
    page: PageId,
    host: Rc<dyn SettingsHost>,
    rows: Vec<RowUi>,
    restore: Retained<NSButton>,
    /// Under Restore defaults: why it didn't restore.
    restore_note: Retained<NSTextField>,
    /// Under the title: a config that can't be read or parsed (red), or what this page fell
    /// back to the defaults for (orange).
    error: Retained<NSTextField>,
    // Controls hold their target weakly: keep it alive here.
    _target: Retained<PagesTarget>,
}

pub(super) struct ModePage {
    view: Retained<NSStackView>,
    state: Rc<State>,
}

impl ModePage {
    pub(super) fn new(mtm: MainThreadMarker, page: PageId, host: Rc<dyn SettingsHost>) -> Self {
        let view = page_stack(mtm, page);
        let model = page_model(page, &Config::default());
        let state = Rc::new_cyclic(|weak: &Weak<State>| {
            let target = PagesTarget::new(mtm, weak.clone());
            let error = note_label(mtm);
            view.addArrangedSubview(&error);
            fill_width(&view, &error);
            let mut rows = Vec::new();
            let recorder = |kind, index: usize| {
                let weak = weak.clone();
                RecorderField::new(mtm, kind, move |event| {
                    if let Some(state) = weak.upgrade() {
                        state.on_recorder(index, event);
                    }
                })
            };
            if let Some(h) = &model.hotkey {
                let field = recorder(RecorderKind::Hotkey, rows.len());
                let note = labelled(mtm, &view, "Hotkey", &field);
                rows.push(RowUi {
                    what: What::Hotkey {
                        name: h.key,
                        id: h.id,
                    },
                    control: Control::Recorder(field),
                    note,
                });
            }
            for (title, group) in &model.groups {
                group_header(mtm, &view, title);
                if group.iter().all(|r| matches!(r.kind, RowKind::Cell(_))) {
                    cells_grid(mtm, &view, group, &mut rows, &recorder);
                    continue;
                }
                for row in group {
                    let (control, note) = match row.kind {
                        RowKind::Text | RowKind::Number => {
                            let field = NSTextField::textFieldWithString(&NSString::new(), mtm);
                            // SAFETY: `target` outlives the field (see `State`).
                            unsafe {
                                field.setTarget(Some(&target));
                                field.setAction(Some(sel!(textChanged:)));
                            }
                            if let Some(cell) = field.cell() {
                                cell.setSendsActionOnEndEditing(true);
                            }
                            width(&field, FIELD_WIDTH);
                            let note = labelled(mtm, &view, row.label, &field);
                            (Control::Text(field), note)
                        }
                        kind => {
                            let kind = if kind == RowKind::TwoKeys {
                                RecorderKind::TwoKeys
                            } else {
                                RecorderKind::Key
                            };
                            let field = recorder(kind, rows.len());
                            let note = labelled(mtm, &view, row.label, &field);
                            (Control::Recorder(field), note)
                        }
                    };
                    rows.push(RowUi {
                        what: What::Setting(row.clone()),
                        control,
                        note,
                    });
                }
            }
            // SAFETY: as above.
            let restore = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Restore defaults"),
                    Some(&target),
                    Some(sel!(restoreDefaults:)),
                    mtm,
                )
            };
            let footer = NSStackView::new(mtm);
            footer.addView_inGravity(&restore, NSStackViewGravity::Trailing);
            view.addArrangedSubview(&footer);
            fill_width(&view, &footer);
            let restore_note = note_label(mtm);
            restore_note.setAlignment(NSTextAlignment::Right);
            view.addArrangedSubview(&restore_note);
            fill_width(&view, &restore_note);
            view.setCustomSpacing_afterView(4.0, &footer);
            view.setCustomSpacing_afterView(4.0, &error);
            State {
                page,
                host,
                rows,
                restore,
                restore_note,
                error,
                _target: target,
            }
        });
        ModePage { view, state }
    }

    pub(super) fn view(&self) -> &NSView {
        &self.view
    }

    /// Re-reads `config.toml` and the hotkey status; clears every note.
    pub(super) fn refresh(&self) {
        self.state.refresh();
    }
}

impl State {
    fn refresh(&self) {
        let (config, warnings) = match self.host.config_text().and_then(|text| {
            ConfigDoc::parse(&text).map_err(|e| format!("config.toml has an error: {e}"))?;
            Ok(Config::parse(&text))
        }) {
            Ok(parsed) => parsed,
            Err(e) => {
                self.set_enabled(false);
                set_note(&self.error, Some(&sentence(&e)), red());
                return;
            }
        };
        self.set_enabled(true);
        set_note(&self.restore_note, None, red());
        // What this page fell back to the defaults for: shown, but the page stays usable
        // so the user can fix it here.
        let fell_back: Vec<String> = page_warnings(self.page, &warnings)
            .iter()
            .map(|w| sentence(w))
            .collect();
        let fell_back = (!fell_back.is_empty()).then(|| fell_back.join("\n"));
        set_note(
            &self.error,
            fell_back.as_deref(),
            NSColor::systemOrangeColor(),
        );
        let model = page_model(self.page, &config);
        let status = self.host.hotkey_status();
        for ui in &self.rows {
            set_note(&ui.note, None, red());
            let value = match &ui.what {
                What::Hotkey { id, .. } => {
                    let value = model.hotkey.as_ref().map_or("", |h| &h.value);
                    if !value.is_empty() && status.contains(&(*id, false)) {
                        let orange = NSColor::systemOrangeColor();
                        set_note(&ui.note, Some("In use by another app"), orange);
                    }
                    value.to_string()
                }
                What::Setting(row) => model
                    .groups
                    .iter()
                    .flat_map(|g| &g.1)
                    .find(|r| r.key == row.key && r.kind == row.kind)
                    .map(|r| r.value.clone())
                    .unwrap_or_default(),
            };
            match &ui.control {
                Control::Recorder(f) => f.set_value(&value),
                Control::Text(f) => {
                    f.setStringValue(&NSString::from_str(&value));
                    // An empty points alphabet means the hint letters: show them, greyed.
                    if let What::Setting(row) = &ui.what
                        && row.table == ["points"]
                    {
                        f.setPlaceholderString(Some(&NSString::from_str(&config.hint.alphabet)));
                    }
                }
            }
        }
    }

    fn set_enabled(&self, on: bool) {
        for ui in &self.rows {
            match &ui.control {
                Control::Recorder(f) => f.setEnabled(on),
                Control::Text(f) => f.setEnabled(on),
            }
        }
        self.restore.setEnabled(on);
    }

    fn on_recorder(&self, index: usize, event: RecorderEvent) {
        let note = &self.rows[index].note;
        match event {
            RecorderEvent::Started => {
                self.host.suspend_hotkeys();
                // Clears every note, old clashes included.
                self.refresh();
            }
            RecorderEvent::Notice(text) => set_note(note, Some(text), secondary()),
            RecorderEvent::Ended(value) => {
                set_note(note, None, red());
                // Hotkeys back first: saving re-registers them, which must not happen
                // while they're suspended.
                self.host.resume_hotkeys();
                match value {
                    Some(value) => self.commit(index, value),
                    // The status may have changed while they were off.
                    None => self.refresh(),
                }
            }
        }
    }

    /// Checks `value` for row `index` against the file as it is now, then saves it.
    fn commit(&self, index: usize, value: String) {
        let ui = &self.rows[index];
        let text = match self.host.config_text() {
            Ok(text) => text,
            Err(e) => return self.refused(index, &e),
        };
        let (table, key, mine, value): (&[&str], &str, String, String) = match &ui.what {
            What::Hotkey { name, .. } => (&["hotkeys"], name, name.to_string(), value),
            What::Setting(row) => match row.kind {
                RowKind::Cell(i) => {
                    let mut cells = Config::parse(&text).0.keys.grid.cells;
                    let Some(c) = value.chars().next() else {
                        return;
                    };
                    cells[i] = c;
                    (
                        row.table,
                        row.key,
                        format!("Cell {c}"),
                        cells.iter().collect(),
                    )
                }
                RowKind::Number => {
                    let current = current_value(&Config::parse(&text).0, row.table, row.key);
                    match parse_number(row.table, row.key, &value) {
                        Ok(n) if Some(n.to_string()) == current => self.refresh(),
                        Ok(n) => self.apply(index, Edit::set_float(row.table, row.key, n)),
                        Err(e) => self.refused(index, &e),
                    }
                    return;
                }
                RowKind::Text
                    if Some(value.trim())
                        == current_value(&Config::parse(&text).0, row.table, row.key)
                            .as_deref() =>
                {
                    return self.refresh();
                }
                _ => (row.table, row.key, row.label.to_string(), value),
            },
        };
        match clashes_after(&text, table, key, &value) {
            Ok(clashes) if clashes.is_empty() => self.apply(index, edit_for(table, key, &value)),
            Ok(clashes) => self.refused(index, &clash_note(&clashes, &mine)),
            Err(e) => self.refused(index, &e),
        }
    }

    fn apply(&self, index: usize, edit: Edit) {
        let saved = self.host.apply(edit);
        self.refresh();
        if let Err(e) = saved {
            set_note(&self.rows[index].note, Some(&sentence(&e)), red());
        }
    }

    /// Shows the file's values again, and why row `index` wasn't saved.
    fn refused(&self, index: usize, why: &str) {
        self.refresh();
        set_note(&self.rows[index].note, Some(&sentence(why)), red());
    }

    fn text_changed(&self, sender: &AnyObject) {
        let index = self.rows.iter().position(|ui| match &ui.control {
            Control::Text(f) => std::ptr::eq(Retained::as_ptr(f).cast::<AnyObject>(), sender),
            Control::Recorder(_) => false,
        });
        if let Some(index) = index
            && let Control::Text(f) = &self.rows[index].control
        {
            self.commit(index, f.stringValue().to_string());
        }
    }

    /// Puts the page back to its defaults in one save, unless that would clash with
    /// another mode's hotkey or keys: then nothing changes and the note says why.
    fn restore_defaults(&self) {
        super::recorder::cancel_active();
        let Some(edit) = restore_defaults(self.page) else {
            return;
        };
        let saved =
            self.host
                .config_text()
                .and_then(|text| match restore_clashes(&text, self.page)? {
                    clashes if clashes.is_empty() => self.host.apply(edit),
                    clashes => Err(restore_note(&clashes)),
                });
        self.refresh();
        if let Err(e) = saved {
            set_note(&self.restore_note, Some(&sentence(&e)), red());
        }
    }
}

/// `s` with a capital first letter: core's messages start lowercase.
fn sentence(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn red() -> Retained<NSColor> {
    NSColor::systemRedColor()
}

fn secondary() -> Retained<NSColor> {
    NSColor::secondaryLabelColor()
}

fn set_note(note: &NSTextField, text: Option<&str>, color: Retained<NSColor>) {
    note.setStringValue(&NSString::from_str(text.unwrap_or("")));
    note.setTextColor(Some(&color));
    note.setHidden(text.is_none());
}

/// A hidden small wrapping line.
fn note_label(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let note = NSTextField::wrappingLabelWithString(&NSString::new(), mtm);
    note.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    note.setHidden(true);
    note
}

fn width(view: &NSView, points: f64) {
    view.widthAnchor()
        .constraintEqualToConstant(points)
        .setActive(true);
}

fn group_header(mtm: MainThreadMarker, page: &NSStackView, title: &str) {
    let header = NSTextField::labelWithString(&NSString::from_str(title), mtm);
    header.setFont(Some(&NSFont::boldSystemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    header.setTextColor(Some(&secondary()));
    if let Some(last) = page.arrangedSubviews().lastObject() {
        page.setCustomSpacing_afterView(24.0, &last);
    }
    page.addArrangedSubview(&header);
}

/// Adds `content` with a note under it to `page`, full width; returns the note.
fn with_note(mtm: MainThreadMarker, page: &NSStackView, content: &NSView) -> Retained<NSTextField> {
    let block = NSStackView::new(mtm);
    block.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    block.setAlignment(NSLayoutAttribute::Leading);
    block.setSpacing(4.0);
    let note = note_label(mtm);
    block.addArrangedSubview(content);
    block.addArrangedSubview(&note);
    page.addArrangedSubview(&block);
    fill_width(page, &block);
    for v in [content, &**note] {
        v.widthAnchor()
            .constraintEqualToAnchor(&block.widthAnchor())
            .setActive(true);
    }
    note
}

/// A full-width row: `title` on the left, `control` on the right, a note under them.
fn labelled(
    mtm: MainThreadMarker,
    page: &NSStackView,
    title: &str,
    control: &NSView,
) -> Retained<NSTextField> {
    let row = NSStackView::new(mtm);
    row.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    row.addView_inGravity(
        &NSTextField::labelWithString(&NSString::from_str(title), mtm),
        NSStackViewGravity::Leading,
    );
    if control.downcast_ref::<RecorderField>().is_some() {
        width(control, FIELD_WIDTH);
    }
    row.addView_inGravity(control, NSStackViewGravity::Trailing);
    with_note(mtm, page, &row)
}

/// The nine cell fields, laid out 3×3 like the grid, with one note for all of them.
fn cells_grid(
    mtm: MainThreadMarker,
    page: &NSStackView,
    cells: &[Row],
    rows: &mut Vec<RowUi>,
    recorder: &dyn Fn(RecorderKind, usize) -> Retained<RecorderField>,
) {
    let grid = NSStackView::new(mtm);
    grid.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    grid.setAlignment(NSLayoutAttribute::Leading);
    grid.setSpacing(6.0);
    let mut fields = Vec::new();
    for line in cells.chunks(3) {
        let stack = NSStackView::new(mtm);
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        stack.setSpacing(6.0);
        for row in line {
            let field = recorder(RecorderKind::Letter, rows.len() + fields.len());
            field.setToolTip(Some(&NSString::from_str(row.label)));
            width(&field, CELL_WIDTH);
            stack.addArrangedSubview(&field);
            fields.push((row.clone(), field));
        }
        grid.addArrangedSubview(&stack);
    }
    let note = with_note(mtm, page, &grid);
    for (row, field) in fields {
        rows.push(RowUi {
            what: What::Setting(row),
            control: Control::Recorder(field),
            note: note.clone(),
        });
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `PagesTarget` doesn't implement
    // Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "VimosSettingsModePage"]
    #[ivars = Weak<State>]
    struct PagesTarget;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for PagesTarget {}

    impl PagesTarget {
        // SAFETY: the signature matches a control action.
        #[unsafe(method(textChanged:))]
        fn text_changed(&self, sender: &AnyObject) {
            if let Some(state) = self.ivars().upgrade() {
                state.text_changed(sender);
            }
        }

        // SAFETY: the signature matches a control action.
        #[unsafe(method(restoreDefaults:))]
        fn restore_defaults(&self, _sender: Option<&AnyObject>) {
            if let Some(state) = self.ivars().upgrade() {
                state.restore_defaults();
            }
        }
    }
);

impl PagesTarget {
    fn new(mtm: MainThreadMarker, state: Weak<State>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }
}
