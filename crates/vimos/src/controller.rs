//! Drives hint and scroll modes through a `Platform`. OS-independent and unit-tested
//! against a fake backend; the daemon owns one and feeds it commands and capture events.
use std::sync::Arc;
use vimos_core::{
    Config, DEFAULT_MERGE_IOU, Element, ElementId, HintMode, HintOutcome, Rect, ScrollArea, ScrollAreaId, ScrollMode,
    ScrollOutcome, collapse_rows, merge_overlapping, visible,
};
use vimos_platform::{CaptureEvent, Platform, WindowInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Hint,
    Scroll,
    Reload,
}

pub type EventSink = Arc<dyn Fn(CaptureEvent) + Send + Sync>;

enum Mode {
    Idle,
    Hint { mode: HintMode, window: WindowInfo, elements: Vec<Element> },
    Scroll { mode: ScrollMode, areas: Vec<ScrollArea> },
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
        Controller { platform, config, sink, mode: Mode::Idle, generation: 0 }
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
        matches!(self.mode, Mode::Hint { .. }).then_some(self.generation)
    }

    pub fn command(&mut self, command: Command) {
        if !matches!(self.mode, Mode::Idle) {
            self.end();
            return;
        }
        let result = match command {
            Command::Hint => self.start_hint(),
            Command::Scroll => self.start_scroll(),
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
        let CaptureEvent::Key(key) = event else { return };
        self.generation += 1;
        match &mut self.mode {
            Mode::Idle => {}
            Mode::Hint { mode, .. } => {
                let outcome = mode.on_key(key);
                self.apply_hint(outcome);
            }
            Mode::Scroll { mode, .. } => {
                let outcome = mode.on_key(key);
                self.apply_scroll(outcome);
            }
        }
    }

    fn start_hint(&mut self) -> vimos_platform::Result<()> {
        let window = self.platform.focused_window()?;
        let found = self.platform.actionable_elements(&window)?;
        let elements = collapse_rows(merge_overlapping(visible(found, window.frame), DEFAULT_MERGE_IOU));
        let (mode, outcome) = HintMode::new(&elements, &self.config.alphabet());
        if outcome == HintOutcome::Cancel {
            return Ok(());
        }
        self.mode = Mode::Hint { mode, window, elements };
        self.apply_hint(outcome);
        if matches!(self.mode, Mode::Hint { .. }) {
            self.platform.key_capture().start(self.boxed_sink())?;
        }
        Ok(())
    }

    fn start_scroll(&mut self) -> vimos_platform::Result<()> {
        let window = self.platform.focused_window()?;
        let areas = self.platform.scroll_areas(&window)?;
        let focused = self.platform.focused_scroll_area(&window);
        let (mode, outcome) = ScrollMode::new(areas.clone(), focused, self.config.scroll.line, &self.config.alphabet());
        if outcome == ScrollOutcome::Exit {
            return Ok(());
        }
        self.mode = Mode::Scroll { mode, areas };
        self.apply_scroll(outcome);
        self.platform.key_capture().start(self.boxed_sink())?;
        Ok(())
    }

    fn apply_hint(&mut self, outcome: HintOutcome) {
        let Mode::Hint { mode, window, elements } = &self.mode else { return };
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
                let (window, element) = (window.clone(), elements.iter().find(|e| e.id == id).cloned());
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
        let Mode::Scroll { areas, .. } = &self.mode else { return };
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
                if let Some(a) = area_of(area) {
                    self.platform.overlay().show_outline(a.frame);
                }
                Ok(())
            }
            ScrollOutcome::Scroll { area, dx, dy } => area_of(area).map_or(Ok(()), |a| self.platform.scroll(&a, dx, dy)),
            ScrollOutcome::ScrollTo { area, edge } => area_of(area).map_or(Ok(()), |a| self.platform.scroll_to(&a, edge)),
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
