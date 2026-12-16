// Standalone macOS Notch / Dynamic Island bridge for Fridae (AppKit + SwiftUI).
//
// Supports two transports:
//   1. Fridae HTTP/BUS mode:
//        FridaeNotchIsland --api http://127.0.0.1:47528 --token <secret>
//   2. Stdin/Stdout JSON line mode (default when --api is omitted):
//        Reads IslandSnapshot JSON lines on stdin; emits user action JSON lines on stdout
//        (e.g. {"action":"pause"}, {"action":"resume"}, {"action":"stop"}, {"action":"cancel_background"}, {"action":"open_chat","chat":"..."}).
//
// Compile check:
//   swiftc -framework AppKit -framework SwiftUI packaging/macos/FridaeNotchIsland.swift -o FridaeNotchIsland

import AppKit
import Combine
import Foundation
import SwiftUI

// MARK: - Data Models

struct IslandLogEntry: Codable, Identifiable, Equatable {
    var id: String { "\(ts_ms)-\(kind)-\(text)" }
    let ts_ms: UInt64
    let kind: String
    let text: String
}

struct IslandAlert: Codable, Equatable {
    let kind: String      // success | error | cancelled
    let title: String
    let detail: String
    let chat_id: String
    let ts_ms: UInt64
}

struct IslandSnapshot: Codable, Equatable {
    var visual_state: String = "idle" // idle | background | interactive | alert | skydive
    var expanded: Bool = false
    var chat_id: String = ""
    var parent_chat_id: String = ""
    var title: String = ""
    var subtitle: String = ""
    var started_at_ms: UInt64 = 0
    var paused: Bool = false
    var voice_listening: Bool = false
    var active_background_count: Int = 0
    var alert: IslandAlert? = nil
    var logs: [IslandLogEntry] = []
}

struct NotchGeometry: Equatable {
    let screenFrame: NSRect
    let notchWidth: CGFloat
    let notchHeight: CGFloat
    let hasNotch: Bool
}

// MARK: - Physical Notch Detection

enum NotchDetector {
    /// Detect the physical notch via NSScreen (`safeAreaInsets`, `auxiliaryTopLeftArea`, `auxiliaryTopRightArea`).
    /// Prefers the notched screen or primary screen (`NSScreen.screens.first`) — never `NSScreen.main` so
    /// the Island never jumps monitors when app focus changes.
    static func detect() -> NotchGeometry {
        let screens = NSScreen.screens
        var primary: NotchGeometry?

        for (idx, screen) in screens.enumerated() {
            let geom = geometry(for: screen)
            if idx == 0 { primary = geom }
            if geom.hasNotch { return geom }
        }
        return primary ?? NotchGeometry(
            screenFrame: NSRect(x: 0, y: 0, width: 1440, height: 900),
            notchWidth: 0,
            notchHeight: 0,
            hasNotch: false
        )
    }

    private static func geometry(for screen: NSScreen) -> NotchGeometry {
        let frame = screen.frame
        if #available(macOS 12.0, *) {
            let topInset = screen.safeAreaInsets.top
            if topInset > 0 {
                var width: CGFloat = 188
                if let left = screen.auxiliaryTopLeftArea, let right = screen.auxiliaryTopRightArea {
                    let gap = frame.width - left.width - right.width
                    if gap > 40 && gap < frame.width * 0.5 {
                        width = gap
                    }
                }
                return NotchGeometry(
                    screenFrame: frame,
                    notchWidth: width,
                    notchHeight: topInset,
                    hasNotch: true
                )
            }
        }
        return NotchGeometry(screenFrame: frame, notchWidth: 0, notchHeight: 0, hasNotch: false)
    }
}

// MARK: - Non-Activating NSPanel Subclass

final class NonActivatingIslandPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    init(contentRect: NSRect) {
        super.init(
            contentRect: contentRect,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 1)
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        hidesOnDeactivate = false
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        isMovable = false
        isReleasedWhenClosed = false
        ignoresMouseEvents = true
    }
}

// MARK: - Observable Store & Transport Bridge

final class IslandStore: ObservableObject {
    @Published var snap = IslandSnapshot()
    @Published var audioLevel: Double = 0.0
    @Published var hovered: Bool = false
    @Published var nowMs: UInt64 = UInt64(Date().timeIntervalSince1970 * 1000)
    @Published var geometry: NotchGeometry = NotchDetector.detect()

    var onAction: ((String, [String: Any]) -> Void)?
    var onLayoutChanged: (() -> Void)?

    private var clockTimer: Timer?

    init() {
        clockTimer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            self?.nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
        }
    }

    var isExpanded: Bool {
        snap.visual_state == "background" && (snap.expanded || hovered)
    }

    func apply(_ next: IslandSnapshot) {
        DispatchQueue.main.async {
            if self.snap != next {
                self.snap = next
                self.onLayoutChanged?()
            }
        }
    }

    func applyAudio(_ level: Double) {
        DispatchQueue.main.async {
            self.audioLevel = max(0.0, min(1.0, level))
        }
    }

    func send(_ action: String, extra: [String: Any] = [:]) {
        onAction?(action, extra)
    }
}

// MARK: - SwiftUI Dynamic Island Views

struct WaveformRibbonView: View {
    let level: Double
    let active: Bool

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { timeline in
            Canvas { ctx, size in
                let t = timeline.date.timeIntervalSinceReferenceDate
                let mid = size.height / 2
                let amp = active ? (3.5 + 11.5 * level) : 2.0
                let steps = 48
                for layer in 0..<4 {
                    var path = Path()
                    for i in 0...steps {
                        let xFrac = Double(i) / Double(steps)
                        let phase = xFrac * Double.pi * 2.0
                        let wave = 0.65 * sin(phase * 3.1 - t * 4.8 + Double(layer) * 0.35)
                            + 0.35 * sin(phase * 5.2 + t * 3.6 + Double(layer) * 0.5)
                        let env = pow(sin(xFrac * Double.pi), 1.6)
                        let pt = CGPoint(x: xFrac * size.width, y: mid + wave * env * amp)
                        if i == 0 { path.move(to: pt) } else { path.addLine(to: pt) }
                    }
                    let alpha = layer == 0 ? 0.96 : (0.18 + 0.16 * Double(4 - layer) / 4.0)
                    ctx.stroke(
                        path,
                        with: .color(Color(red: 0.36, green: 0.64, blue: 1.0).opacity(alpha)),
                        lineWidth: layer == 0 ? 2.0 : 1.1
                    )
                }
            }
        }
        .frame(width: 68, height: 22)
    }
}

struct IslandRootView: View {
    @ObservedObject var store: IslandStore

    private var elapsedText: String {
        guard store.snap.started_at_ms > 0, store.nowMs >= store.snap.started_at_ms else {
            return "0:00"
        }
        let secs = Int((store.nowMs - store.snap.started_at_ms) / 1000)
        return String(format: "%d:%02d", secs / 60, secs % 60)
    }

    var body: some View {
        let state = store.snap.visual_state
        let hasNotch = store.geometry.hasNotch

        VStack(spacing: 0) {
            if state != "idle" {
                VStack(alignment: .leading, spacing: 8) {
                    if state == "background" {
                        backgroundHeader
                        if store.isExpanded {
                            backgroundDrawer
                        }
                    } else if state == "interactive" {
                        interactiveBody
                    } else if state == "alert" {
                        alertBody
                    } else {
                        skydiveFallbackBody
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, hasNotch ? max(34, store.geometry.notchHeight) + 6 : 10)
                .padding(.bottom, 12)
                .frame(maxWidth: .infinity)
                .background(
                    RoundedRectangle(cornerRadius: hasNotch ? 22 : 20, style: .continuous)
                        .fill(Color.black)
                        .overlay(
                            RoundedRectangle(cornerRadius: hasNotch ? 22 : 20, style: .continuous)
                                .stroke(Color.white.opacity(0.08), lineWidth: 1)
                        )
                        .shadow(color: Color.black.opacity(0.45), radius: 16, x: 0, y: 8)
                )
                .onHover { inside in
                    withAnimation(.spring(response: 0.34, dampingFraction: 0.78)) {
                        store.hovered = inside
                    }
                    store.onLayoutChanged?()
                }
                .onTapGesture {
                    if state == "background" {
                        store.send("expand", extra: ["expanded": !store.snap.expanded])
                    } else if state == "alert" {
                        store.send("dismiss")
                    }
                }
                .transition(.scale(scale: 0.88, anchor: .top).combined(with: .opacity))
            }
            Spacer(minLength: 0)
        }
        .animation(.spring(response: 0.36, dampingFraction: 0.78), value: store.snap.visual_state)
        .animation(.spring(response: 0.34, dampingFraction: 0.78), value: store.isExpanded)
    }

    private var backgroundHeader: some View {
        HStack(spacing: 10) {
            Circle()
                .fill(Color(red: 0.36, green: 0.64, blue: 1.0))
                .frame(width: 8, height: 8)
            Text(store.snap.title.isEmpty ? "Working in background" : store.snap.title)
                .font(.system(size: 13, weight: .semibold))
                .foregroundColor(.white)
                .lineLimit(1)
            Spacer(minLength: 6)
            Text(elapsedText)
                .font(.system(size: 12, weight: .medium).monospacedDigit())
                .foregroundColor(Color.white.opacity(0.65))
        }
    }

    private var backgroundDrawer: some View {
        VStack(alignment: .leading, spacing: 8) {
            Divider().background(Color.white.opacity(0.1))
            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(store.snap.logs.suffix(8)) { entry in
                        Text(entry.text)
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundColor(Color.white.opacity(entry.kind == "error" ? 0.95 : 0.72))
                            .lineLimit(2)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 132)
            HStack(spacing: 8) {
                Button("Open chat") {
                    store.send("open_chat", extra: ["chat": store.snap.chat_id])
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                Spacer()
                Button("Cancel") {
                    store.send("cancel_background", extra: ["chat": store.snap.chat_id])
                }
                .buttonStyle(.bordered)
                .tint(.red)
                .controlSize(.small)
            }
        }
    }

    private var interactiveBody: some View {
        HStack(spacing: 10) {
            WaveformRibbonView(level: store.audioLevel, active: store.snap.voice_listening && !store.snap.paused)
            VStack(alignment: .leading, spacing: 2) {
                Text(store.snap.title.isEmpty ? "Computer use" : store.snap.title)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundColor(.white)
                    .lineLimit(1)
                Text(store.snap.subtitle.isEmpty ? (store.snap.paused ? "Paused" : "Listening…") : store.snap.subtitle)
                    .font(.system(size: 11.5))
                    .foregroundColor(Color.white.opacity(0.68))
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
            Button(store.snap.paused ? "Resume" : "Pause") {
                store.send(store.snap.paused ? "resume" : "pause", extra: ["chat": store.snap.chat_id])
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            Button("Stop") {
                store.send("stop", extra: ["chat": store.snap.chat_id])
            }
            .buttonStyle(.bordered)
            .tint(.red)
            .controlSize(.small)
        }
    }

    private var alertBody: some View {
        let kind = store.snap.alert?.kind ?? "success"
        let dotColor: Color = kind == "error"
            ? .red
            : (kind == "cancelled" ? Color.white.opacity(0.55) : Color(red: 0.36, green: 0.64, blue: 1.0))
        return HStack(spacing: 10) {
            Circle().fill(dotColor).frame(width: 8, height: 8)
            VStack(alignment: .leading, spacing: 2) {
                Text(store.snap.title)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundColor(.white)
                    .lineLimit(1)
                if !store.snap.subtitle.isEmpty {
                    Text(store.snap.subtitle)
                        .font(.system(size: 11.5))
                        .foregroundColor(Color.white.opacity(0.68))
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 0)
        }
    }

    private var skydiveFallbackBody: some View {
        HStack(spacing: 10) {
            Circle()
                .fill(store.snap.paused ? Color.orange : Color(red: 0.36, green: 0.64, blue: 1.0))
                .frame(width: 8, height: 8)
            VStack(alignment: .leading, spacing: 2) {
                Text(store.snap.title.isEmpty ? "Computer use" : store.snap.title)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundColor(.white)
                    .lineLimit(1)
                if !store.snap.subtitle.isEmpty {
                    Text(store.snap.subtitle)
                        .font(.system(size: 11.5))
                        .foregroundColor(Color.white.opacity(0.68))
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 4)
            Button("Stop") {
                store.send("stop", extra: ["chat": store.snap.chat_id])
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
        }
    }
}

// MARK: - App Delegate & CLI Entrypoint

final class IslandAppDelegate: NSObject, NSApplicationDelegate {
    let apiURL: String?
    let token: String?
    let store = IslandStore()
    var panel: NonActivatingIslandPanel!

    init(apiURL: String?, token: String?) {
        self.apiURL = apiURL
        self.token = token
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        let geom = NotchDetector.detect()
        store.geometry = geom

        panel = NonActivatingIslandPanel(contentRect: frameForCurrentState())
        let host = NSHostingView(rootView: IslandRootView(store: store))
        host.wantsLayer = true
        host.layer?.backgroundColor = NSColor.clear.cgColor
        panel.contentView = host

        store.onLayoutChanged = { [weak self] in
            self?.syncPanelFrame()
        }
        store.onAction = { [weak self] action, extra in
            self?.dispatchAction(action, extra: extra)
        }

        NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.store.geometry = NotchDetector.detect()
            self?.syncPanelFrame()
        }

        syncPanelFrame()
        if let api = apiURL, !api.isEmpty {
            startHttpBridge(baseURL: api, token: token ?? "")
        } else {
            startStdinBridge()
        }
    }

    private func frameForCurrentState() -> NSRect {
        let geom = store.geometry
        let state = store.snap.visual_state
        let expanded = store.isExpanded
        let topSafe: CGFloat = geom.hasNotch ? max(geom.notchHeight, 34) : 0
        let minW: CGFloat = geom.hasNotch ? max(geom.notchWidth + 168, 360) : 340
        let size: CGSize
        switch (state, expanded) {
        case ("idle", _):
            size = CGSize(width: geom.hasNotch ? max(geom.notchWidth, 180) : 220, height: geom.hasNotch ? topSafe : 36)
        case ("background", true):
            size = CGSize(width: max(428, minW), height: topSafe + 264)
        case ("background", false):
            size = CGSize(width: max(408, minW), height: topSafe + 64)
        case ("interactive", _):
            size = CGSize(width: max(464, minW), height: topSafe + 80)
        case ("alert", _):
            size = CGSize(width: max(420, minW), height: topSafe + 76)
        default:
            size = CGSize(width: max(420, minW), height: topSafe + 76)
        }
        let x = geom.screenFrame.origin.x + (geom.screenFrame.width - size.width) / 2.0
        let topMargin: CGFloat = geom.hasNotch ? 0 : 8
        let y = geom.screenFrame.origin.y + geom.screenFrame.height - size.height - topMargin
        return NSRect(x: x, y: y, width: size.width, height: size.height)
    }

    private func syncPanelFrame() {
        let state = store.snap.visual_state
        let target = frameForCurrentState()
        panel.setFrame(target, display: true, animate: false)
        if state == "idle" {
            panel.ignoresMouseEvents = true
            panel.orderOut(nil)
        } else {
            panel.ignoresMouseEvents = false
            panel.orderFrontRegardless()
        }
    }

    private func dispatchAction(_ action: String, extra: [String: Any]) {
        var payload = extra
        payload["action"] = action
        if let api = apiURL, !api.isEmpty, let url = URL(string: "\(api)/api/execution-mode/control") {
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            if let tok = token, !tok.isEmpty {
                req.setValue(tok, forHTTPHeaderField: "X-Token")
            }
            req.httpBody = try? JSONSerialization.data(withJSONObject: payload)
            URLSession.shared.dataTask(with: req).resume()
        } else if let data = try? JSONSerialization.data(withJSONObject: payload),
                  let line = String(data: data, encoding: .utf8) {
            print(line)
            fflush(stdout)
        }
    }

    private func startStdinBridge() {
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let decoder = JSONDecoder()
            while let line = readLine(strippingNewline: true) {
                guard let data = line.data(using: .utf8) else { continue }
                if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                   let lvl = obj["audio_level"] as? Double {
                    self?.store.applyAudio(lvl)
                    continue
                }
                if let snap = try? decoder.decode(IslandSnapshot.self, from: data) {
                    self?.store.apply(snap)
                }
            }
            DispatchQueue.main.async { NSApp.terminate(nil) }
        }
    }

    private func startHttpBridge(baseURL: String, token: String) {
        let base = baseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        // Initial fetch of /api/execution-mode
        if let url = URL(string: "\(base)/api/execution-mode") {
            var req = URLRequest(url: url)
            if !token.isEmpty { req.setValue(token, forHTTPHeaderField: "X-Token") }
            URLSession.shared.dataTask(with: req) { [weak self] data, _, _ in
                guard let data = data,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let islandObj = obj["island"],
                      let islandData = try? JSONSerialization.data(withJSONObject: islandObj),
                      let snap = try? JSONDecoder().decode(IslandSnapshot.self, from: islandData) else { return }
                self?.store.apply(snap)
            }.resume()
        }
        // Long-poll /api/events loop
        DispatchQueue.global(qos: .utility).async { [weak self] in
            var after = 0
            let decoder = JSONDecoder()
            while true {
                guard let url = URL(string: "\(base)/api/events?after=\(after)\(after == 0 ? "&wait=0" : "")") else {
                    Thread.sleep(forTimeInterval: 1.0)
                    continue
                }
                var req = URLRequest(url: url)
                req.timeoutInterval = 35
                if !token.isEmpty { req.setValue(token, forHTTPHeaderField: "X-Token") }
                let sem = DispatchSemaphore(value: 0)
                URLSession.shared.dataTask(with: req) { data, _, _ in
                    defer { sem.signal() }
                    guard let data = data,
                          let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
                    if let last = obj["last"] as? Int { after = max(after, last) }
                    guard let events = obj["events"] as? [[String: Any]] else { return }
                    for ev in events {
                        if let eid = ev["id"] as? Int { after = max(after, eid) }
                        let kind = (ev["kind"] as? String) ?? ""
                        if kind == "island" {
                            if let d = try? JSONSerialization.data(withJSONObject: ev),
                               let snap = try? decoder.decode(IslandSnapshot.self, from: d) {
                                self?.store.apply(snap)
                            }
                        } else if kind == "island_audio", let lvl = ev["level"] as? Double {
                            self?.store.applyAudio(lvl)
                        }
                    }
                }.resume()
                sem.wait()
            }
        }
    }
}

// Parse --api / --token arguments
var apiArg: String?
var tokenArg: String?
let args = CommandLine.arguments
var idx = 1
while idx < args.count {
    if args[idx] == "--api", idx + 1 < args.count {
        apiArg = args[idx + 1]
        idx += 2
    } else if args[idx] == "--token", idx + 1 < args.count {
        tokenArg = args[idx + 1]
        idx += 2
    } else {
        idx += 1
    }
}

let app = NSApplication.shared
let delegate = IslandAppDelegate(apiURL: apiArg, token: tokenArg)
app.delegate = delegate
app.run()
