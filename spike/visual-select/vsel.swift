// Prototype: OCR a window, find start/end phrases, select by a held synthetic drag, copy, print clipboard.
// usage: vsel <pid> <startPhrase> <endPhrase> [none|shift|option|fn] [stepDelayMs] [whole-drag|down-only|flags-only|per-event]
import AppKit; import Vision; import ApplicationServices
let a = CommandLine.arguments
let pid = pid_t(a[1])!; let startP = a[2]; let endP = a[3]
let mod = a.count > 4 ? a[4] : "none"; let stepMs = a.count > 5 ? UInt32(a[5])! : 120
let hold = a.count > 6 ? a[6] : "whole-drag"  // whole-drag | down-only | flags-only | per-event
func attr(_ e: AXUIElement, _ n: String) -> AnyObject? { var v: AnyObject?; AXUIElementCopyAttributeValue(e, n as CFString, &v); return v }
let app = AXUIElementCreateApplication(pid)
NSRunningApplication(processIdentifier: pid)?.activate()
usleep(400_000)
guard let win = (attr(app, "AXFocusedWindow") ?? (attr(app, "AXWindows") as? [AXUIElement])?.first as AnyObject?) else { print("no window"); exit(1) }
let w = win as! AXUIElement
var pos = CGPoint.zero, size = CGSize.zero
AXValueGetValue(attr(w, "AXPosition") as! AXValue, .cgPoint, &pos)
AXValueGetValue(attr(w, "AXSize") as! AXValue, .cgSize, &size)
let png = NSTemporaryDirectory() + "vsel.png"
let t0 = Date()
let p = Process(); p.launchPath = "/usr/sbin/screencapture"
p.arguments = ["-x", "-R\(Int(pos.x)),\(Int(pos.y)),\(Int(size.width)),\(Int(size.height))", png]; p.launch(); p.waitUntilExit()
let tCap = Date()
let img = NSImage(contentsOfFile: png)!; var r = CGRect(origin: .zero, size: img.size)
let cg = img.cgImage(forProposedRect: &r, context: nil, hints: nil)!
let req = VNRecognizeTextRequest(); req.recognitionLevel = .fast; req.usesLanguageCorrection = false
try! VNImageRequestHandler(cgImage: cg).perform([req])
print("capture \(Int(tCap.timeIntervalSince(t0)*1000)) ms, ocr \(Int(Date().timeIntervalSince(tCap)*1000)) ms, window \(Int(size.width))x\(Int(size.height))")
// normalized (bottom-left origin) -> screen points (top-left origin)
func toScreen(_ b: CGRect) -> CGRect {
  CGRect(x: pos.x + b.minX * size.width, y: pos.y + (1 - b.maxY) * size.height, width: b.width * size.width, height: b.height * size.height)
}
func find(_ phrase: String) -> CGRect? {
  for o in req.results ?? [] {
    guard let c = o.topCandidates(1).first else { continue }
    if let rg = c.string.range(of: phrase), let bb = try? c.boundingBox(for: rg) { return toScreen(bb.boundingBox) }
  }
  return nil
}
guard let s = find(startP), let e = find(endP) else { print("phrase not found by OCR"); for o in req.results ?? [] { print("  ocr:", o.topCandidates(1).first!.string) }; exit(2) }
let start = CGPoint(x: s.minX + 1, y: s.midY)          // left edge of first char
let end = CGPoint(x: e.maxX - 1, y: e.midY)            // right edge of last char
print("start \(start) end \(end)")
let src = CGEventSource(stateID: .hidSystemState)
let flags: CGEventFlags = mod == "shift" ? .maskShift : mod == "option" ? .maskAlternate : mod == "fn" ? .maskSecondaryFn : []
let modKey: CGKeyCode? = mod == "shift" ? 56 : mod == "option" ? 58 : mod == "fn" ? 63 : nil
let saved = CGEvent(source: nil)!.location
let pb = NSPasteboard.general; let before = pb.changeCount
func post(_ t: CGEventType, _ pt: CGPoint) { let ev = CGEvent(mouseEventSource: src, mouseType: t, mouseCursorPosition: pt, mouseButton: .left)!; ev.flags = (hold == "down-only" && t != .leftMouseDown) ? [] : flags; ev.post(tap: .cghidEventTap)
  if hold == "per-event", let k = modKey { usleep(5_000); CGEvent(keyboardEventSource: src, virtualKey: k, keyDown: false)!.post(tap: .cghidEventTap) } }
func modDown() { if hold == "flags-only" || hold == "per-event" { return }; if let k = modKey { let ev = CGEvent(keyboardEventSource: src, virtualKey: k, keyDown: true)!; ev.flags = flags; ev.post(tap: .cghidEventTap) } }
func modUp() { if hold == "flags-only" || hold == "per-event" { return }; if let k = modKey { CGEvent(keyboardEventSource: src, virtualKey: k, keyDown: false)!.post(tap: .cghidEventTap) } }
func sysFlags() -> String { let f = CGEventSource.flagsState(.hidSystemState); let c = CGEventSource.flagsState(.combinedSessionState); return "hid shift=\(f.contains(.maskShift)) fn=\(f.contains(.maskSecondaryFn)); session shift=\(c.contains(.maskShift)) fn=\(c.contains(.maskSecondaryFn))" }
modDown()
post(.mouseMoved, start); usleep(50_000)
post(.leftMouseDown, start); usleep(30_000)
if hold == "down-only" { modUp() }
usleep(stepMs * 1000)
print("system modifier state while dragging: \(sysFlags())")
// simulate keypress-driven extension: several hops, the way h/j/k/l/w would move it
let hops = 6
for i in 1...hops { let f = CGFloat(i) / CGFloat(hops); post(.leftMouseDragged, CGPoint(x: start.x + (end.x - start.x) * f, y: start.y + (end.y - start.y) * f)); usleep(stepMs * 1000) }
print("system modifier state after drags: \(sysFlags())")
post(.leftMouseUp, end); usleep(80_000)
if hold != "down-only" { modUp() }
let c1 = CGEvent(keyboardEventSource: src, virtualKey: 8, keyDown: true)!; c1.flags = .maskCommand; c1.post(tap: .cghidEventTap)
let c2 = CGEvent(keyboardEventSource: src, virtualKey: 8, keyDown: false)!; c2.flags = .maskCommand; c2.post(tap: .cghidEventTap)
usleep(300_000)
CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: saved, mouseButton: .left)!.post(tap: .cghidEventTap)
print(pb.changeCount == before ? "CLIPBOARD UNCHANGED" : "COPIED: \(pb.string(forType: .string)!.debugDescription)")
