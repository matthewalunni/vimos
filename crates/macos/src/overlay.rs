//! A transparent, click-through, non-activating panel over the screen that holds the
//! focused window. It never becomes key, so focus (and AeroSpace's view of it) is untouched.
use crate::coords::{ax_to_cocoa, label_origin_in, typed_range};
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSBoxType, NSColor, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSPanel, NSScreen, NSTextField, NSTitlePosition, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSMutableAttributedString, NSPoint, NSRange, NSRect, NSSize, NSString,
};
use vimos_core::Rect;
use vimos_platform::Overlay;

/// Above menus and the Dock (NSScreenSaverWindowLevel).
const LEVEL: isize = 1000;

pub struct MacOverlay {
    mtm: MainThreadMarker,
    panel: Retained<NSPanel>,
    font_size: f64,
}

fn ns_rect(r: Rect) -> NSRect {
    NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.w, r.h))
}

fn yellow() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.969, 0.820, 0.329, 1.0)
}

impl MacOverlay {
    pub fn new(mtm: MainThreadMarker, font_size: f64) -> MacOverlay {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(10., 10.)),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setIgnoresMouseEvents(true);
        panel.setHidesOnDeactivate(false);
        panel.setLevel(LEVEL);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        unsafe { panel.setReleasedWhenClosed(false) };
        MacOverlay {
            mtm,
            panel,
            font_size,
        }
    }

    pub fn set_font_size(&mut self, size: f64) {
        self.font_size = size;
    }

    /// Primary screen height, and the frame (AX coordinates) of the screen holding `near`.
    fn screen_for(&self, near: Option<Rect>) -> (f64, Rect) {
        let screens = NSScreen::screens(self.mtm);
        let frames: Vec<NSRect> = screens.iter().map(|s| s.frame()).collect();
        let primary_h = frames.first().map_or(1000.0, |f| f.size.height);
        let to_ax = |f: &NSRect| Rect {
            x: f.origin.x,
            y: primary_h - (f.origin.y + f.size.height),
            w: f.size.width,
            h: f.size.height,
        };
        let pick = near.and_then(|n| {
            let (cx, cy) = (n.x + n.w / 2.0, n.y + n.h / 2.0);
            frames
                .iter()
                .map(to_ax)
                .find(|s| cx >= s.x && cx < s.x + s.w && cy >= s.y && cy < s.y + s.h)
        });
        (
            primary_h,
            pick.unwrap_or_else(|| {
                frames.first().map(to_ax).unwrap_or(Rect {
                    x: 0.,
                    y: 0.,
                    w: 1000.,
                    h: 1000.,
                })
            }),
        )
    }

    /// Clears the panel, moves it over the right screen and returns that screen (AX coordinates).
    fn prepare(&self, near: Option<Rect>) -> (Retained<NSView>, Rect) {
        let (primary_h, screen) = self.screen_for(near);
        self.panel
            .setFrame_display(ns_rect(ax_to_cocoa(screen, primary_h)), false);
        let view = self.panel.contentView().expect("panel has a content view");
        view.setSubviews(&NSArray::new());
        (view, screen)
    }
}

fn bounds(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    rects.reduce(|a, b| {
        let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
        let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    })
}

impl MacOverlay {
    /// A yellow border around `frame` (AX coordinates) inside the panel covering `screen`.
    fn outline(&self, view: &NSView, screen: Rect, frame: Rect, width: f64) {
        let local = Rect {
            x: frame.x - screen.x,
            y: screen.h - (frame.y - screen.y) - frame.h,
            ..frame
        };
        let outline = NSBox::initWithFrame(self.mtm.alloc(), ns_rect(local));
        outline.setBoxType(NSBoxType::Custom);
        outline.setTitlePosition(NSTitlePosition::NoTitle);
        outline.setBorderWidth(width);
        outline.setBorderColor(&yellow());
        outline.setFillColor(&NSColor::clearColor());
        view.addSubview(&outline);
    }

    /// A plain label in the hint style.
    fn label(&self, text: &str) -> Retained<NSTextField> {
        let field =
            NSTextField::labelWithString(&NSString::from_str(&format!(" {text} ")), self.mtm);
        field.setFont(Some(&NSFont::boldSystemFontOfSize(self.font_size)));
        field.setDrawsBackground(true);
        field.setBackgroundColor(Some(&yellow()));
        field.setTextColor(Some(&NSColor::blackColor()));
        field.sizeToFit();
        field
    }
}

impl Overlay for MacOverlay {
    fn show_labels(&self, labels: &[(Rect, String)], typed: &str) {
        let (view, screen) = self.prepare(bounds(labels.iter().map(|(r, _)| *r)));
        let font = NSFont::boldSystemFontOfSize(self.font_size);
        let (bg, fg) = (yellow(), NSColor::blackColor());
        // Typed letters fade into the label so the remaining ones stand out.
        let dim = NSColor::colorWithSRGBRed_green_blue_alpha(0.541, 0.427, 0.102, 1.0);
        for (frame, label) in labels {
            let shown = NSString::from_str(&format!(" {} ", label.to_uppercase()));
            let text_value = NSMutableAttributedString::initWithString(
                NSMutableAttributedString::alloc(),
                &shown,
            );
            let all = NSRange::new(0, shown.length());
            unsafe {
                text_value.addAttribute_value_range(NSFontAttributeName, &font, all);
                text_value.addAttribute_value_range(NSForegroundColorAttributeName, &fg, all);
                if let Some((start, len)) = typed_range(label, typed) {
                    text_value.addAttribute_value_range(
                        NSForegroundColorAttributeName,
                        &dim,
                        NSRange::new(start, len),
                    );
                }
            }
            let text = NSTextField::labelWithAttributedString(&text_value, self.mtm);
            text.setDrawsBackground(true);
            text.setBackgroundColor(Some(&bg));
            text.sizeToFit();
            let size = text.frame().size;
            // A point (zero-size frame) gets its label centred on it.
            let at = if frame.w == 0.0 && frame.h == 0.0 {
                Rect {
                    x: frame.x - size.width / 2.0,
                    y: frame.y - size.height / 2.0,
                    ..*frame
                }
            } else {
                *frame
            };
            let (x, y) = label_origin_in(screen, at, size.height);
            text.setFrameOrigin(NSPoint::new(x, y));
            view.addSubview(&text);
        }
        self.panel.orderFrontRegardless();
    }

    fn show_outline(&self, frame: Rect) {
        let (view, screen) = self.prepare(Some(frame));
        self.outline(&view, screen, frame, 3.0);
        self.panel.orderFrontRegardless();
    }

    fn show_search(&self, area: Rect, prompt: &str, matches: &[Rect], current: Option<Rect>) {
        let (view, screen) = self.prepare(Some(area));
        self.outline(&view, screen, area, 1.0);
        for m in matches
            .iter()
            .filter(|m| m.w > 0.0 && m.intersection(&area).is_some())
        {
            self.outline(&view, screen, *m, 1.5);
        }
        if let Some(c) = current.filter(|c| c.w > 0.0) {
            self.outline(&view, screen, c, 3.5);
        }
        let text = self.label(prompt);
        let h = text.frame().size.height;
        let at = Rect {
            x: area.x + 8.0,
            y: area.y + area.h - h - 8.0,
            w: 0.0,
            h,
        };
        let (x, y) = label_origin_in(screen, at, h);
        text.setFrameOrigin(NSPoint::new(x, y));
        view.addSubview(&text);
        self.panel.orderFrontRegardless();
    }

    fn show_grid(&self, area: Rect, cells: &[(Rect, char)]) {
        let (view, screen) = self.prepare(Some(area));
        for (cell, key) in cells {
            self.outline(&view, screen, *cell, 1.0);
            let text = self.label(&key.to_ascii_uppercase().to_string());
            text.sizeToFit();
            let size = text.frame().size;
            let centre = Rect {
                x: cell.x + (cell.w - size.width) / 2.0,
                y: cell.y + (cell.h - size.height) / 2.0,
                w: size.width,
                h: size.height,
            };
            let (x, y) = label_origin_in(screen, centre, size.height);
            text.setFrameOrigin(NSPoint::new(x, y));
            view.addSubview(&text);
        }
        self.panel.orderFrontRegardless();
    }

    fn hide(&self) {
        self.panel.orderOut(None);
    }
}
