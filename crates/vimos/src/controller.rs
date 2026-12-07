//! Drives hint and scroll modes through a `Platform`. OS-independent and unit-tested
//! against a fake backend; the daemon owns one and feeds it commands and capture events.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use vimos_core::{
    Action, Config, DEFAULT_MERGE_IOU, Element, ElementId, GridMode, GridOutcome, HintMode,
    HintOutcome, Key, MouseStep, OcrLine, Rect, ScrollAction, ScrollArea, ScrollAreaId, ScrollMode,
    ScrollOutcome, Search, SearchOutcome, TextGrid, VisualMode, VisualOutcome, area_containing,
    collapse_rows, fitted_point_grid, key_matches, max_points, merge_overlapping, visible,
};
use vimos_platform::{CaptureEvent, Platform, PlatformError, WindowInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Hint,
    /// Labels on an even grid of points over the display (warpd's hint mode).
    /// `move_only` moves the pointer there instead of clicking.
    Points {
        move_only: bool,
    },
    Scroll,
    Grid,
    Visual,
    Reload,
    /// Open the Settings window: handled by the daemon, never reaches the controller.
    Settings,
}

/// Visual mode wants the text in `area` read (capture + OCR, off the main thread) after
/// `delay_ms`, with the result handed back through `Controller::on_text`. The capture is
/// of the window at `window` alone, so nothing behind a translucent terminal is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextRequest {
    pub generation: u64,
    pub area: Rect,
    pub window: Rect,
    pub delay_ms: u64,
}

/// How often visual mode re-reads the screen while selecting, to follow scrolling text.
pub const VISUAL_REFRESH_MS: u64 = 300;

pub type EventSink = Arc<dyn Fn(CaptureEvent) + Send + Sync>;

enum Mode {
    Idle,
    /// Hint and points modes: labels on `elements`, which are real ones or grid points.
    Hint {
        mode: HintMode,
        elements: Vec<Element>,
        target: Target,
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
    Visual(Box<Visual>),
}

/// What typing a label acts on.
#[derive(Clone)]
enum Target {
    /// Real elements of `window`, pressed through the platform.
    Window(WindowInfo),
    /// Grid points: click (or only move the pointer to) the centre of the label's frame.
    Points { move_only: bool },
}

struct Visual {
    /// `None` until the first screen read arrives.
    mode: Option<VisualMode>,
    window: WindowInfo,
    area: Rect,
    linewise: bool,
    /// Showing a message; the next key ends the mode.
    notice: bool,
    /// `y` was pressed: copy once a fresh read has caught up with any scrolling.
    yank_pending: bool,
}

pub struct Controller<P: Platform> {
    platform: P,
    config: Config,
    sink: EventSink,
    mode: Mode,
    generation: u64,
    /// Bumped per visual session, so a screen read from an earlier one is dropped.
    /// (Separate from `generation`, which every key bumps.)
    session: u64,
    text_request: Option<TextRequest>,
    read_in_flight: bool,
}

impl<P: Platform> Controller<P> {
    pub fn new(platform: P, config: Config, sink: EventSink) -> Self {
        Controller {
            platform,
            config,
            sink,
            mode: Mode::Idle,
            generation: 0,
            session: 0,
            text_request: None,
            read_in_flight: false,
        }
    }

    pub fn platform(&self) -> &P {
        &self.platform
    }

    pub fn platform_mut(&mut self) -> &mut P {
        &mut self.platform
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
        matches!(
            self.mode,
            Mode::Hint { .. } | Mode::Grid { .. } | Mode::Visual(_)
        )
        .then_some(self.generation)
    }

    pub fn command(&mut self, command: Command) {
        if !matches!(self.mode, Mode::Idle) {
            self.end();
            return;
        }
        let result = match command {
            Command::Hint => self.start_hint(),
            Command::Points { move_only } => self.start_points(move_only),
            Command::Scroll => self.start_scroll(),
            Command::Grid => self.start_grid(),
            Command::Visual => self.start_visual(None, false),
            Command::Reload | Command::Settings => Ok(()),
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
        if event == CaptureEvent::MouseDown {
            // The user's own button is already down: only lift ours where it is.
            self.end_releasing(true);
            return;
        }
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
                        k if key_matches(
                            self.config.keys.scroll.get(ScrollAction::SearchNext).first,
                            k,
                        ) =>
                        {
                            if let Some(o) = s.next_match() {
                                self.apply_search(o);
                            }
                        }
                        k if key_matches(
                            self.config.keys.scroll.get(ScrollAction::SearchPrev).first,
                            k,
                        ) =>
                        {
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
            Mode::Visual(v) => {
                let loading_or_waiting = v.mode.is_none() || v.yank_pending;
                if v.notice || (loading_or_waiting && key == Key::Esc) {
                    self.end();
                    return;
                }
                if loading_or_waiting {
                    return;
                }
                let Some(mode) = v.mode.as_mut() else { return };
                if mode.held().is_some() && key_matches(mode.copy_key(), key) {
                    // The drag points come from a read that may be a line behind by now:
                    // copy only after a fresh one has been applied.
                    v.yank_pending = true;
                    if !self.read_in_flight {
                        self.text_request = Some(TextRequest {
                            generation: self.session,
                            area: v.area,
                            window: v.window.frame,
                            delay_ms: 0,
                        });
                    }
                    return;
                }
                let outcome = mode.on_key(key);
                self.apply_visual(outcome);
            }
        }
    }

    /// The next screen read visual mode wants, if any. The daemon runs it and calls
    /// `on_text`; only one read is out at a time.
    pub fn take_text_request(&mut self) -> Option<TextRequest> {
        let req = self.text_request.take();
        if req.is_some() {
            self.read_in_flight = true;
        }
        req
    }

    /// A screen read finished. Reads from an earlier visual session are dropped.
    pub fn on_text(&mut self, generation: u64, result: vimos_platform::Result<Vec<OcrLine>>) {
        if generation != self.session {
            return;
        }
        self.read_in_flight = false;
        let Mode::Visual(v) = &mut self.mode else {
            return;
        };
        let lines = match result {
            Ok(lines) => lines,
            Err(e) if v.mode.is_some() => {
                // A re-read failed (slow capture): keep the selection and try again.
                eprintln!("vimos: {e}");
                self.queue_refresh();
                return;
            }
            Err(e @ PlatformError::NoScreenRecording) => {
                eprintln!("vimos: {e}");
                v.notice = true;
                self.platform
                    .overlay()
                    .show_search(v.area, &e.to_string(), &[], None);
                return;
            }
            Err(e) => {
                eprintln!("vimos: {e}");
                self.end();
                return;
            }
        };
        let grid = TextGrid::new(lines);
        let outcome = match v.mode.as_mut() {
            Some(mode) => mode.on_text(grid),
            None => {
                let (mode, outcome) = VisualMode::new(
                    grid,
                    &self.config.alphabet(),
                    v.linewise,
                    &self.config.keys.visual,
                );
                v.mode = Some(mode);
                outcome
            }
        };
        self.apply_visual(outcome);
        // A pending `y` copies now that the drag has followed this read.
        if let Mode::Visual(v) = &mut self.mode
            && v.yank_pending
            && let Some(mode) = v.mode.as_mut()
        {
            let outcome = mode.on_key(mode.copy_key());
            self.apply_visual(outcome);
        }
    }

    fn start_hint(&mut self) -> vimos_platform::Result<()> {
        let window = self.platform.focused_window()?;
        let found = self.platform.actionable_elements(&window)?;
        let elements = collapse_rows(merge_overlapping(
            visible(found, window.frame),
            DEFAULT_MERGE_IOU,
        ));
        let alphabet = self.config.alphabet();
        self.start_labels(elements, &alphabet, Target::Window(window))
    }

    fn start_points(&mut self, move_only: bool) -> vimos_platform::Result<()> {
        // Points don't need a window: with none (an empty desktop), use the pointer's display.
        let near = self.platform.focused_window().ok().map(|w| w.frame);
        let display = self.platform.display_frame(near)?;
        let alphabet = self.config.points_alphabet();
        let max = max_points(alphabet.len());
        let points = fitted_point_grid(display, self.config.points.spacing, max);
        self.start_labels(points, &alphabet, Target::Points { move_only })
    }

    /// Hint mode over `elements`: draws their labels and takes the keyboard.
    fn start_labels(
        &mut self,
        elements: Vec<Element>,
        alphabet: &[char],
        target: Target,
    ) -> vimos_platform::Result<()> {
        let (mode, outcome) = HintMode::new(&elements, alphabet);
        if outcome == HintOutcome::Cancel {
            return Ok(());
        }
        self.mode = Mode::Hint {
            mode,
            elements,
            target,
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
            ScrollMode::window(window.frame, &self.config.keys.scroll)
        } else {
            ScrollMode::new(
                areas,
                focused,
                &self.config.alphabet(),
                &self.config.keys.scroll,
            )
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
        let (mode, outcome) = GridMode::new(window.frame, &self.config.keys.grid);
        self.mode = Mode::Grid { mode };
        self.apply_grid(outcome);
        self.platform.key_capture().start(self.boxed_sink())?;
        Ok(())
    }

    /// Visual mode on `area` (the focused window when `None`). From scroll mode, key
    /// capture is already running.
    fn start_visual(&mut self, area: Option<Rect>, linewise: bool) -> vimos_platform::Result<()> {
        let window = self.platform.focused_window()?;
        let capturing = !matches!(self.mode, Mode::Idle);
        let area = area.unwrap_or(window.frame);
        self.session += 1;
        self.read_in_flight = false;
        self.text_request = Some(TextRequest {
            generation: self.session,
            area,
            window: window.frame,
            delay_ms: 0,
        });
        self.mode = Mode::Visual(Box::new(Visual {
            mode: None,
            window,
            area,
            linewise,
            notice: false,
            yank_pending: false,
        }));
        if !capturing {
            self.platform.key_capture().start(self.boxed_sink())?;
        }
        Ok(())
    }

    fn apply_visual(&mut self, outcome: VisualOutcome) {
        let Mode::Visual(v) = &mut self.mode else {
            return;
        };
        let modifier = self.config.select_modifier_for(&v.window.app_id);
        let area = v.area;
        let overlay = self.platform.overlay();
        match outcome {
            VisualOutcome::Labels { labels, typed } => overlay.show_labels(&labels, &typed),
            VisualOutcome::Prompt { query, matches } => {
                overlay.show_search(area, &format!("/{query}"), &matches, None)
            }
            VisualOutcome::Mouse {
                steps,
                cursor,
                linewise,
            } => {
                if let Err(e) = self.platform.mouse(&steps, modifier) {
                    eprintln!("vimos: {e}");
                    self.end();
                    return;
                }
                let label = if linewise {
                    "-- VISUAL LINE --"
                } else {
                    "-- VISUAL --"
                };
                self.platform
                    .overlay()
                    .show_search(area, label, &[], Some(cursor));
            }
            VisualOutcome::Yank { steps } => {
                // End first: the key tap runs on this thread, so while it's on, our own
                // Cmd-C would wait in it for as long as copy_selection waits for the clipboard.
                // The mode no longer holds the mouse, so end() doesn't release it.
                self.end();
                let result = self
                    .platform
                    .mouse(&steps, modifier)
                    .and_then(|()| self.platform.copy_selection());
                if let Err(e) = result {
                    eprintln!("vimos: copy didn't reach the clipboard: {e}");
                }
                return;
            }
            VisualOutcome::Cancel { steps, message } => {
                if !steps.is_empty()
                    && let Err(e) = self.platform.mouse(&steps, modifier)
                {
                    eprintln!("vimos: {e}");
                }
                match message {
                    Some(m) => {
                        eprintln!("vimos: {m}");
                        v.notice = true;
                        self.platform.overlay().show_search(area, &m, &[], None);
                    }
                    None => self.end(),
                }
                return;
            }
            VisualOutcome::Ignored => {}
        }
        self.queue_refresh();
    }

    /// While visual mode is up (picking or selecting), keep one re-read of the screen
    /// queued, so labels and the drag follow scrolling text.
    fn queue_refresh(&mut self) {
        let Mode::Visual(v) = &self.mode else { return };
        if v.mode.is_some() && !v.notice && !self.read_in_flight && self.text_request.is_none() {
            let delay_ms = if v.yank_pending { 0 } else { VISUAL_REFRESH_MS };
            self.text_request = Some(TextRequest {
                generation: self.session,
                area: v.area,
                window: v.window.frame,
                delay_ms,
            });
        }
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
            elements,
            target,
        } = &self.mode
        else {
            return;
        };
        match outcome {
            HintOutcome::Continue { typed, visible } => {
                // Sets, not scans: points mode can have thousands of labels.
                let visible: HashSet<ElementId> = visible.into_iter().collect();
                let frames: HashMap<ElementId, Rect> =
                    elements.iter().map(|e| (e.id, e.frame)).collect();
                let labels: Vec<(Rect, String)> = mode
                    .labels()
                    .iter()
                    .filter(|(_, id)| visible.contains(id))
                    .filter_map(|(l, id)| frames.get(id).map(|f| (*f, l.clone())))
                    .collect();
                self.platform.overlay().show_labels(&labels, &typed);
            }
            HintOutcome::Act { id, action } => {
                let element = elements.iter().find(|e| e.id == id).cloned();
                let target = target.clone();
                // Release the keyboard and hide the labels before acting.
                self.end();
                let Some(element) = element else { return };
                let result = match target {
                    Target::Window(window) => {
                        let prefer = self.config.prefer_for(&window.app_id);
                        self.platform.perform(&window, &element, action, prefer)
                    }
                    Target::Points { move_only } => {
                        let f = element.frame;
                        let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
                        if move_only {
                            self.platform.move_pointer(x, y)
                        } else {
                            self.platform.click_at(x, y, action == Action::RightClick)
                        }
                    }
                };
                if let Err(e) = result {
                    eprintln!("vimos: {e}");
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
            ScrollOutcome::Visual { area, linewise } => {
                let frame = area_of(area).map(|a| a.frame);
                self.platform.overlay().hide();
                self.start_visual(frame, linewise)
            }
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
        self.end_releasing(false);
    }

    /// `in_place`: lift a held mouse where it is instead of dragging back to the anchor.
    fn end_releasing(&mut self, in_place: bool) {
        if matches!(self.mode, Mode::Idle) {
            return;
        }
        if let Mode::Visual(v) = &mut self.mode
            && let Some(mode) = v.mode.as_mut()
        {
            // Never leave the mouse button down.
            let steps: Vec<MouseStep> = if in_place {
                mode.release_in_place()
            } else {
                mode.release()
            };
            if !steps.is_empty()
                && let Err(e) = self
                    .platform
                    .mouse(&steps, self.config.select_modifier_for(&v.window.app_id))
            {
                eprintln!("vimos: {e}");
            }
        }
        self.text_request = None;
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
