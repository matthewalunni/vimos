//! Drives hint and scroll modes through a `Platform`. OS-independent and unit-tested
//! against a fake backend; the daemon owns one and feeds it commands and capture events.
use std::sync::Arc;
use vimos_core::{
    Config, DEFAULT_MERGE_IOU, Element, ElementId, GridMode, GridOutcome, HintMode, HintOutcome,
    Key, Rect, ScrollArea, ScrollAreaId, ScrollMode, ScrollOutcome, Search, SearchOutcome,
    area_containing, collapse_rows, merge_overlapping, visible,
};
use vimos_platform::{CaptureEvent, Platform, WindowInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Hint,
    Scroll,
    Grid,
    Reload,
}

pub type EventSink = Arc<dyn Fn(CaptureEvent) + Send + Sync>;

enum Mode {
    Idle,
    Hint {
        mode: HintMode,
        window: WindowInfo,
        elements: Vec<Element>,
    },
    Scroll {
        mode: ScrollMode,
        areas: Vec<ScrollArea>,
        active: Option<ScrollAreaId>,
        search: Option<Search>,
    },
    Grid {
        mode: GridMode,
    },
}

pub struct Controller<P: Platform> {
    platform: P,
    config: Config,
    sink: EventSink,
    mode: Mode,
    generation: u64,
}

impl<P: Platform> Controller<P> {
    pub fn new(platform: P, config: Config, sink: EventSink) -> Self {
        Controller {
            platform,
            config,
            sink,
            mode: Mode::Idle,
            generation: 0,
        }
    }

    pub fn platform(&self) -> &P {
        &self.platform
    }

    pub fn set_config(&mut self, config: Config) {
        self.config = config;
    }

    /// True while a hint or scroll mode is showing and capturing keys.
    pub fn is_active(&self) -> bool {
        !matches!(self.mode, Mode::Idle)
    }

    /// `Some(generation)` while hint mode is waiting for keys. The daemon schedules
    /// `on_idle(generation)` after `HINT_IDLE_TIMEOUT`; any key bumps the generation.
    pub fn hint_idle_generation(&self) -> Option<u64> {
        matches!(self.mode, Mode::Hint { .. } | Mode::Grid { .. }).then_some(self.generation)
    }

    pub fn command(&mut self, command: Command) {
        if !matches!(self.mode, Mode::Idle) {
            self.end();
            return;
        }
        let result = match command {
            Command::Hint => self.start_hint(),
            Command::Scroll => self.start_scroll(),
            Command::Grid => self.start_grid(),
            Command::Reload => Ok(()),
        };
        if let Err(e) = result {
            eprintln!("vimos: {e}");
            self.end();
        }
    }

    pub fn on_idle(&mut self, generation: u64) {
        if self.hint_idle_generation() == Some(generation) {
            self.end();
        }
    }

    pub fn on_event(&mut self, event: CaptureEvent) {
        if event.ends_mode() {
            self.end();
            return;
        }
        let CaptureEvent::Key(key) = event else {
            return;
        };
        self.generation += 1;
        match &mut self.mode {
            Mode::Idle => {}
            Mode::Hint { mode, .. } => {
                let outcome = mode.on_key(key);
                self.apply_hint(outcome);
            }
            Mode::Scroll { mode, search, .. } => {
                match search {
                    Some(s) if !s.confirmed() => {
                        let outcome = s.on_key(key);
                        self.apply_search(outcome);
                    }
                    Some(s) => match key {
                        Key::Char {
                            c: 'n',
                            shift: false,
                        } => {
                            if let Some(o) = s.next_match() {
                                self.apply_search(o);
                            }
                        }
                        Key::Char { c: 'N', .. }
                        | Key::Char {
                            c: 'n',
                            shift: true,
                        } => {
                            if let Some(o) = s.prev_match() {
                                self.apply_search(o);
                            }
                        }
                        Key::Esc => self.apply_search(SearchOutcome::Cleared),
                        _ => {
                            let outcome = mode.on_key(key);
                            let moves_view = matches!(
                                outcome,
                                ScrollOutcome::Arrow { .. }
                                    | ScrollOutcome::Scroll { .. }
                                    | ScrollOutcome::ScrollTo { .. }
                            );
                            self.apply_scroll(outcome);
                            if moves_view {
                                // The match outline would stay where the row used to be.
                                self.redraw_scroll_outline();
                            }
                        }
                    },
                    None => {
                        let outcome = mode.on_key(key);
                        self.apply_scroll(outcome);
                    }
                }
            }
            Mode::Grid { mode } => {
                let outcome = mode.on_key(key);
                self.apply_grid(outcome);
            }
        }
    }

    fn start_hint(&mut self) -> vimos_platform::Result<()> {
        let window = self.platform.focused_window()?;
        let found = self.platform.actionable_elements(&window)?;
        let elements = collapse_rows(merge_overlapping(
            visible(found, window.frame),
            DEFAULT_MERGE_IOU,
        ));
        let (mode, outcome) = HintMode::new(&elements, &self.config.alphabet());
        if outcome == HintOutcome::Cancel {
            return Ok(());
        }
        self.mode = Mode::Hint {
            mode,
            window,
            elements,
        };
        self.apply_hint(outcome);
        if matches!(self.mode, Mode::Hint { .. }) {
            self.platform.key_capture().start(self.boxed_sink())?;
        }
        Ok(())
    }

    fn start_scroll(&mut self) -> vimos_platform::Result<()> {
        let window = self.platform.focused_window()?;
        let areas = self.platform.scroll_areas(&window)?;
        // Matched against the panes just found, so the window is scanned once.
        let focused = self
            .platform
            .focused_frame()
            .and_then(|f| area_containing(&areas, f));
        // No panes of any kind: scroll the whole window instead.
        let (mut mode, outcome) = if areas.is_empty() {
            ScrollMode::window(window.frame)
        } else {
            ScrollMode::new(areas, focused, &self.config.alphabet())
        };
        mode.set_line(self.config.scroll.line);
        if outcome == ScrollOutcome::Exit {
            return Ok(());
        }
        let areas = mode.areas().to_vec();
        self.mode = Mode::Scroll {
            mode,
            areas,
            active: None,
            search: None,
        };
        self.apply_scroll(outcome);
        self.platform.key_capture().start(self.boxed_sink())?;
        Ok(())
    }

    fn start_grid(&mut self) -> vimos_platform::Result<()> {
        let window = self.platform.focused_window()?;
        let (mode, outcome) = GridMode::new(window.frame);
        self.mode = Mode::Grid { mode };
        self.apply_grid(outcome);
        self.platform.key_capture().start(self.boxed_sink())?;
        Ok(())
    }

    fn apply_grid(&mut self, outcome: GridOutcome) {
        match outcome {
            GridOutcome::Show { area, cells } => self.platform.overlay().show_grid(area, &cells),
            GridOutcome::Click { x, y, right } => {
                self.end();
                if let Err(e) = self.platform.click_at(x, y, right) {
                    eprintln!("vimos: {e}");
                }
            }
            GridOutcome::Cancel => self.end(),
        }
    }

    fn apply_search(&mut self, outcome: SearchOutcome) {
        let Mode::Scroll {
            areas,
            active,
            search,
            ..
        } = &mut self.mode
        else {
            return;
        };
        let Some(area) = active
            .and_then(|id| areas.iter().find(|a| a.id == id))
            .map(|a| a.frame)
        else {
            return;
        };
        match outcome {
            SearchOutcome::Prompt {
                query,
                matches,
                current,
            } => {
                let Some(s) = search.as_ref() else { return };
                let frames: Vec<Rect> = matches
                    .iter()
                    .filter_map(|id| s.item(*id).map(|i| i.frame))
                    .collect();
                let current = current.and_then(|id| s.item(id)).map(|i| i.frame);
                self.platform
                    .overlay()
                    .show_search(area, &format!("/{query}"), &frames, current);
            }
            SearchOutcome::Jump { id, index, total } => {
                let query = search
                    .as_ref()
                    .map(|s| s.query().to_string())
                    .unwrap_or_default();
                let frame = match self.platform.reveal(id) {
                    Ok(f) => f,
                    Err(e) => {
                        eprintln!("vimos: {e}");
                        None
                    }
                };
                let prompt = format!("/{query} [{}/{total}]", index + 1);
                self.platform
                    .overlay()
                    .show_search(area, &prompt, &[], frame);
            }
            SearchOutcome::Cleared => {
                *search = None;
                self.platform.overlay().show_outline(area);
            }
        }
    }

    fn apply_hint(&mut self, outcome: HintOutcome) {
        let Mode::Hint {
            mode,
            window,
            elements,
        } = &self.mode
        else {
            return;
        };
        match outcome {
            HintOutcome::Continue { typed, visible } => {
                let labels: Vec<(Rect, String)> = mode
                    .labels()
                    .iter()
                    .filter(|(_, id)| visible.contains(id))
                    .filter_map(|(l, id)| frame_of(elements, *id).map(|f| (f, l.clone())))
                    .collect();
                self.platform.overlay().show_labels(&labels, &typed);
            }
            HintOutcome::Act { id, action } => {
                let (window, element) = (
                    window.clone(),
                    elements.iter().find(|e| e.id == id).cloned(),
                );
                self.end();
                if let Some(element) = element {
                    let prefer = self.config.prefer_for(&window.app_id);
                    if let Err(e) = self.platform.perform(&window, &element, action, prefer) {
                        eprintln!("vimos: {e}");
                    }
                }
            }
            HintOutcome::Cancel => self.end(),
        }
    }

    fn apply_scroll(&mut self, outcome: ScrollOutcome) {
        let Mode::Scroll {
            areas,
            active,
            search,
            ..
        } = &mut self.mode
        else {
            return;
        };
        let area_of = |id: ScrollAreaId| areas.iter().find(|a| a.id == id).cloned();
        let result = match outcome {
            ScrollOutcome::Picking { labels, typed } => {
                let shown: Vec<(Rect, String)> = labels
                    .into_iter()
                    .filter(|(l, _)| l.starts_with(&typed))
                    .filter_map(|(l, id)| area_of(id).map(|a| (a.frame, l)))
                    .collect();
                self.platform.overlay().show_labels(&shown, &typed);
                Ok(())
            }
            ScrollOutcome::Active { area } => {
                let newly = *active != Some(area);
                *active = Some(area);
                if newly {
                    // A search belongs to the pane it was made in.
                    *search = None;
                }
                match area_of(area) {
                    Some(a) => {
                        // A wheel-only pane is left unfocused, so typing still goes where it did.
                        let focused = if newly && !a.wheel_only {
                            self.platform.focus_area(&a)
                        } else {
                            Ok(())
                        };
                        self.platform.overlay().show_outline(a.frame);
                        focused
                    }
                    None => Ok(()),
                }
            }
            ScrollOutcome::Arrow { arrow, .. } => self.platform.send_arrow(arrow),
            ScrollOutcome::Scroll { area, dx, dy } => {
                area_of(area).map_or(Ok(()), |a| self.platform.scroll(&a, dx, dy))
            }
            ScrollOutcome::ScrollTo { area, edge } => {
                area_of(area).map_or(Ok(()), |a| self.platform.scroll_to(&a, edge))
            }
            ScrollOutcome::StartSearch { area } => match area_of(area) {
                Some(a) => match self.platform.search_items(&a) {
                    Ok(items) => {
                        let (search, outcome) = Search::new(items);
                        if let Mode::Scroll { search: slot, .. } = &mut self.mode {
                            *slot = Some(search);
                        }
                        self.apply_search(outcome);
                        Ok(())
                    }
                    Err(e) => Err(e),
                },
                None => Ok(()),
            },
            ScrollOutcome::Exit => {
                self.end();
                Ok(())
            }
        };
        if let Err(e) = result {
            eprintln!("vimos: {e}");
            self.end();
        }
    }

    fn redraw_scroll_outline(&mut self) {
        if let Mode::Scroll {
            areas,
            active: Some(id),
            ..
        } = &self.mode
            && let Some(a) = areas.iter().find(|a| a.id == *id)
        {
            self.platform.overlay().show_outline(a.frame);
        }
    }

    /// Releases the keyboard first, then hides the overlay, then forgets the mode.
    fn end(&mut self) {
        if matches!(self.mode, Mode::Idle) {
            return;
        }
        self.platform.key_capture().stop();
        self.platform.overlay().hide();
        self.mode = Mode::Idle;
        // Retire any idle timer armed for the mode that just ended.
        self.generation += 1;
    }

    fn boxed_sink(&self) -> Box<dyn FnMut(CaptureEvent) + Send> {
        let sink = self.sink.clone();
        Box::new(move |e| sink(e))
    }
}

fn frame_of(elements: &[Element], id: ElementId) -> Option<Rect> {
    elements.iter().find(|e| e.id == id).map(|e| e.frame)
}
