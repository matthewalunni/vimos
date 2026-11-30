//! Reads the text on screen for visual mode: ScreenCaptureKit captures the area (with
//! vimos's own windows left out, so labels and prompts aren't read back) and Vision's
//! fast text recognizer finds each word and where it is. Safe to call off the main thread.
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{AnyThread, msg_send};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGImage, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSRange, NSString};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedText, VNRectangleObservation,
    VNRequest, VNRequestTextRecognitionLevel,
};
use std::sync::mpsc;
use std::time::Duration;
use vimos_core::{OcrLine, OcrWord, Rect};
use vimos_platform::{PlatformError, Result};

const WAIT: Duration = Duration::from_secs(2);

/// Whether this process may capture the screen.
pub fn screen_recording_allowed() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Asks macOS for Screen Recording permission (shows the prompt once).
pub fn request_screen_recording() {
    CGRequestScreenCaptureAccess();
}

/// The words inside `area` (screen points, top-left origin) of the window whose frame is
/// `window`. Only that window is captured, so text behind a translucent window isn't
/// read; if it can't be found, the display is captured instead (minus vimos's windows).
pub fn read_text(area: Rect, window: Rect) -> Result<Vec<OcrLine>> {
    if !screen_recording_allowed() {
        // Shows the system prompt the first time only; asked here, not at startup, so
        // people who never use visual mode are never asked.
        request_screen_recording();
        return Err(PlatformError::NoScreenRecording);
    }
    autoreleasepool(|_| {
        let image = capture(area, window)?;
        recognize(&image.0, area)
    })
}

/// Holds an image across the completion handler's thread boundary.
struct Image(CFRetained<CGImage>);
unsafe impl Send for Image {}

struct Content(Retained<SCShareableContent>);
unsafe impl Send for Content {}

fn other(what: &str, e: Option<&NSError>) -> PlatformError {
    PlatformError::Other(match e {
        Some(e) => format!("{what}: {}", e.localizedDescription()),
        None => what.to_string(),
    })
}

fn capture(area: Rect, window: Rect) -> Result<Image> {
    let (tx, rx) = mpsc::sync_channel::<std::result::Result<Content, String>>(1);
    let handler = block2::RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            let result = match unsafe { Retained::retain(content) } {
                Some(c) => Ok(Content(c)),
                None => Err(
                    unsafe { error.as_ref() }.map_or("no shareable content".into(), |e| {
                        e.localizedDescription().to_string()
                    }),
                ),
            };
            let _ = tx.send(result);
        },
    );
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
    let content = rx
        .recv_timeout(WAIT)
        .map_err(|_| PlatformError::Timeout)?
        .map_err(PlatformError::Other)?
        .0;

    let as_rect = |f: CGRect| Rect {
        x: f.origin.x,
        y: f.origin.y,
        w: f.size.width,
        h: f.size.height,
    };
    let target = unsafe { content.windows() }
        .iter()
        .filter(|w| unsafe { w.windowLayer() == 0 && w.isOnScreen() })
        .map(|w| (as_rect(unsafe { w.frame() }).iou(&window), w))
        .filter(|(iou, _)| *iou >= 0.8)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, w)| w);
    let (filter, origin) = match target {
        Some(w) => {
            let filter = unsafe {
                SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &w)
            };
            (filter, unsafe { w.frame() }.origin)
        }
        None => {
            let center = (area.x + area.w / 2., area.y + area.h / 2.);
            let displays = unsafe { content.displays() };
            let display = displays
                .iter()
                .find(|d| {
                    let f = unsafe { d.frame() };
                    center.0 >= f.origin.x
                        && center.0 < f.origin.x + f.size.width
                        && center.1 >= f.origin.y
                        && center.1 < f.origin.y + f.size.height
                })
                .or_else(|| displays.firstObject())
                .ok_or_else(|| other("no display", None))?;
            let own = std::process::id() as i32;
            let ours: Vec<_> = unsafe { content.applications() }
                .iter()
                .filter(|a| unsafe { a.processID() } == own)
                .collect();
            let filter = unsafe {
                SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_retained_slice(&ours),
                    &NSArray::new(),
                )
            };
            (filter, unsafe { display.frame() }.origin)
        }
    };
    let scale = f64::from(unsafe { filter.pointPixelScale() }).max(1.0);
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setSourceRect(CGRect::new(
            CGPoint::new(area.x - origin.x, area.y - origin.y),
            CGSize::new(area.w, area.h),
        ));
        config.setWidth((area.w * scale).round() as usize);
        config.setHeight((area.h * scale).round() as usize);
        config.setShowsCursor(false);
    }

    let (tx, rx) = mpsc::sync_channel::<std::result::Result<Image, String>>(1);
    let handler = block2::RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        let result = match std::ptr::NonNull::new(image) {
            Some(p) => Ok(Image(unsafe { CFRetained::retain(p) })),
            None => Err(unsafe { error.as_ref() }
                .map_or("no image".into(), |e| e.localizedDescription().to_string())),
        };
        let _ = tx.send(result);
    });
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&handler),
        )
    };
    rx.recv_timeout(WAIT)
        .map_err(|_| PlatformError::Timeout)?
        .map_err(PlatformError::Other)
}

fn recognize(image: &CGImage, area: Rect) -> Result<Vec<OcrLine>> {
    let options: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &options,
        )
    };
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Fast);
    request.setUsesLanguageCorrection(false);
    let as_request: &VNRequest = &request;
    handler
        .performRequests_error(&NSArray::from_slice(&[as_request]))
        .map_err(|e| other("text recognition", Some(&e)))?;
    let mut lines = Vec::new();
    for observation in request.results().unwrap_or_default().iter() {
        let Some(text) = observation.topCandidates(1).firstObject() else {
            continue;
        };
        let words = word_ranges(&text.string().to_string())
            .into_iter()
            .filter_map(|(word, range)| {
                word_frame(&text, range, area).map(|frame| OcrWord { text: word, frame })
            })
            .collect();
        lines.push(OcrLine { words });
    }
    Ok(lines)
}

/// Each whitespace-separated word with its UTF-16 range, as Vision indexes the string.
fn word_ranges(s: &str) -> Vec<(String, NSRange)> {
    let mut out = Vec::new();
    let mut utf16 = 0;
    let mut current: Option<(String, usize)> = None;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if let Some((w, start)) = current.take() {
                out.push((w, NSRange::new(start, utf16 - start)));
            }
        } else {
            current
                .get_or_insert_with(|| (String::new(), utf16))
                .0
                .push(ch);
        }
        utf16 += ch.len_utf16();
    }
    if let Some((w, start)) = current {
        out.push((w, NSRange::new(start, utf16 - start)));
    }
    out
}

/// A word's frame in screen points. Vision's boxes are normalized with a bottom-left origin.
fn word_frame(text: &VNRecognizedText, range: NSRange, area: Rect) -> Option<Rect> {
    let observation: std::result::Result<Retained<VNRectangleObservation>, Retained<NSError>> =
        unsafe { msg_send![text, boundingBoxForRange: range, error: _] };
    let b = unsafe { observation.ok()?.boundingBox() };
    Some(Rect {
        x: area.x + b.origin.x * area.w,
        y: area.y + (1. - b.origin.y - b.size.height) * area.h,
        w: b.size.width * area.w,
        h: b.size.height * area.h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_ranges_count_utf16() {
        let r = word_ranges("é  ab\tc😀d");
        let got: Vec<(String, usize, usize)> = r
            .into_iter()
            .map(|(w, n)| (w, n.location, n.length))
            .collect();
        assert_eq!(
            got,
            vec![
                ("é".into(), 0, 1),
                ("ab".into(), 3, 2),
                ("c😀d".into(), 6, 4)
            ]
        );
    }

    /// Live check (needs Screen Recording for the terminal running it):
    /// `cargo test -p vimos-macos reads_the_screen -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn reads_the_screen() {
        // VIMOS_OCR_AREA="x,y,w,h" reads another area.
        let v: Vec<f64> = std::env::var("VIMOS_OCR_AREA")
            .unwrap_or("0,0,1200,600".into())
            .split(',')
            .map(|n| n.parse().unwrap())
            .collect();
        let area = Rect {
            x: v[0],
            y: v[1],
            w: v[2],
            h: v[3],
        };
        // The daemon has a window-server connection through NSApplication; a test doesn't.
        unsafe extern "C" {
            fn NSApplicationLoad() -> bool;
        }
        unsafe { NSApplicationLoad() };
        let t = std::time::Instant::now();
        let lines = read_text(area, area).expect("read");
        eprintln!("{} lines in {} ms", lines.len(), t.elapsed().as_millis());
        let grid = vimos_core::TextGrid::new(lines.clone());
        for r in 0..grid.rows().min(12) {
            eprintln!(
                "  row {r} y={:.0}: {}",
                grid.row_frame(r).y,
                grid.row_text(r)
            );
        }
        assert!(!lines.is_empty());
    }
}
