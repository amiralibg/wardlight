// Drives a running Wardlight window on macOS for walkthroughs and screenshots.
//
//   swift scripts/macos-drive.swift <pid> <command> [args...]
//
//   bounds                 print the window's x y w h (points)
//   capture <out.png>      capture only this window (screencapture -l)
//   capture-popup <out.png>  the small window on top (quick access, approval)
//   move <x> <y>           pointer to window-relative point
//   click <x> <y>          left click at window-relative point
//   type <text>            type text (US layout, ASCII)
//   key <name> [cmd]       enter | escape | tab | down | up | <letter>; "cmd" adds ⌘
//   wiggle <seconds>       keep nudging the pointer (GPUI only redraws a
//                          non-key window around input)
//
// click/type/key first activate Wardlight and exit with status 3, sending
// nothing, if it doesn't become the frontmost app.
//
// Needs Accessibility permission for the terminal that runs it.

import AppKit
import CoreGraphics
import Foundation

let args = CommandLine.arguments
guard args.count >= 3, let pid = Int32(args[1]) else {
    FileHandle.standardError.write("usage: macos-drive.swift <pid> <command> [args]\n".data(using: .utf8)!)
    exit(2)
}

func window() -> (id: CGWindowID, frame: CGRect)? {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    for w in list {
        guard (w[kCGWindowOwnerPID as String] as? Int32) == pid, (w[kCGWindowLayer as String] as? Int) == 0,
              let b = w[kCGWindowBounds as String] as? [String: CGFloat], let id = w[kCGWindowNumber as String] as? CGWindowID else { continue }
        let frame = CGRect(x: b["X"] ?? 0, y: b["Y"] ?? 0, width: b["Width"] ?? 0, height: b["Height"] ?? 0)
        if frame.width > 100 { return (id, frame) }
    }
    return nil
}

if args[2] == "capture-popup" {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    let mine = list.filter { ($0[kCGWindowOwnerPID as String] as? Int32) == pid && ($0[kCGWindowLayer as String] as? Int ?? 0) > 50 }
    guard let id = mine.first?[kCGWindowNumber as String] as? CGWindowID, args.count > 3 else {
        FileHandle.standardError.write("no popup\n".data(using: .utf8)!)
        exit(1)
    }
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-o", "-l", String(id), args[3]]
    try? p.run()
    p.waitUntilExit()
    exit(p.terminationStatus)
}

guard let (wid, frame) = window() else {
    FileHandle.standardError.write("no window for pid \(pid)\n".data(using: .utf8)!)
    exit(1)
}

func point(_ x: String, _ y: String) -> CGPoint {
    CGPoint(x: frame.minX + CGFloat(Double(x) ?? 0), y: frame.minY + CGFloat(Double(y) ?? 0))
}

func mouse(_ type: CGEventType, _ p: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
}

let keycodes: [String: CGKeyCode] = [
    "enter": 36, "escape": 53, "tab": 48, "down": 125, "up": 126, "left": 123, "right": 124, "space": 49, "delete": 51,
    "a": 0, "b": 11, "c": 8, "d": 2, "e": 14, "f": 3, "g": 5, "h": 4, "i": 34, "j": 38, "k": 40, "l": 37, "m": 46,
    "n": 45, "o": 31, "p": 35, "q": 12, "r": 15, "s": 1, "t": 17, "u": 32, "v": 9, "w": 13, "x": 7, "y": 16, "z": 6,
    "1": 18, "2": 19, "3": 20, "4": 21, ",": 43,
]

func key(_ code: CGKeyCode, cmd: Bool = false) {
    // A real ⌘ press around the key, so apps see the modifier go up again.
    if cmd {
        let d = CGEvent(keyboardEventSource: nil, virtualKey: 55, keyDown: true)
        d?.flags = .maskCommand
        d?.post(tap: .cghidEventTap)
        usleep(12_000)
    }
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        e?.flags = cmd ? .maskCommand : []
        e?.post(tap: .cghidEventTap)
        usleep(12_000)
    }
    if cmd {
        let u = CGEvent(keyboardEventSource: nil, virtualKey: 55, keyDown: false)
        u?.flags = []
        u?.post(tap: .cghidEventTap)
        usleep(12_000)
    }
}

// US layout: (key code, needs shift). GPUI reads key codes, so each
// character must be a real key press, not a Unicode payload.
let usKeys: [Character: (CGKeyCode, Bool)] = {
    var m: [Character: (CGKeyCode, Bool)] = [:]
    for (k, v) in keycodes where k.count == 1 {
        let ch = Character(k)
        m[ch] = (v, false)
        if ch.isLetter { m[Character(k.uppercased())] = (v, true) }
    }
    let extra: [(Character, CGKeyCode, Bool)] = [
        ("5", 23, false), ("6", 22, false), ("7", 26, false), ("8", 28, false), ("9", 25, false), ("0", 29, false),
        ("-", 27, false), ("_", 27, true), ("=", 24, false), ("+", 24, true), (".", 47, false), ("/", 44, false),
        (" ", 49, false), ("@", 19, true), ("!", 18, true), ("#", 20, true), ("$", 21, true), (":", 41, true), (";", 41, false),
    ]
    for (c, k, sft) in extra { m[c] = (k, sft) }
    return m
}()

func type(_ s: String) {
    for ch in s {
        guard let (code, shift) = usKeys[ch] else { continue }
        if shift {
            let d = CGEvent(keyboardEventSource: nil, virtualKey: 56, keyDown: true)
            d?.flags = .maskShift
            d?.post(tap: .cghidEventTap)
        }
        for down in [true, false] {
            let e = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
            e?.flags = shift ? .maskShift : []
            e?.post(tap: .cghidEventTap)
            usleep(8_000)
        }
        if shift {
            let u = CGEvent(keyboardEventSource: nil, virtualKey: 56, keyDown: false)
            u?.flags = []
            u?.post(tap: .cghidEventTap)
        }
    }
}

/// Input goes through the global HID tap, so it lands in whatever app is
/// in front. Bring Wardlight forward and refuse to send anything unless it
/// really is frontmost, so keys never leak into another app.
func requireFront() {
    if let app = NSRunningApplication(processIdentifier: pid), !app.isActive {
        app.activate()
        for _ in 0..<20 where NSWorkspace.shared.frontmostApplication?.processIdentifier != pid {
            usleep(50_000)
        }
    }
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
        FileHandle.standardError.write("wardlight is not the frontmost app; not sending input\n".data(using: .utf8)!)
        exit(3)
    }
}

if ["click", "type", "key"].contains(args[2]) {
    requireFront()
}

switch args[2] {
case "bounds":
    print("\(Int(frame.minX)) \(Int(frame.minY)) \(Int(frame.width)) \(Int(frame.height)) id=\(wid)")
case "capture":
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-o", "-l", String(wid), args[3]]
    try p.run()
    p.waitUntilExit()
case "move":
    mouse(.mouseMoved, point(args[3], args[4]))
case "click":
    let p = point(args[3], args[4])
    mouse(.mouseMoved, p)
    usleep(30_000)
    mouse(.leftMouseDown, p)
    usleep(40_000)
    mouse(.leftMouseUp, p)
case "type":
    type(args[3...].joined(separator: " "))
case "key":
    if let code = keycodes[args[3].lowercased()] { key(code, cmd: args.count > 4 && args[4] == "cmd") }
case "wiggle":
    let until = Date().addingTimeInterval(Double(args[3]) ?? 1)
    var i = 0
    while Date() < until {
        mouse(.mouseMoved, CGPoint(x: frame.maxX - 30 + CGFloat(i % 2), y: frame.maxY - 20))
        i += 1
        usleep(50_000)
    }
default:
    FileHandle.standardError.write("unknown command\n".data(using: .utf8)!)
    exit(2)
}
