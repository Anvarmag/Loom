#if DEBUG && os(macOS)
import AppKit
import CLoomMacDisplay
import CLoomBridge
import LoomBridge
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

final class RustPageChangeTests: XCTestCase {
    override func invokeTest() { withWindows { super.invokeTest() } }

    private var windows: [NSWindow] = []
    func testBlurCapturesEachPictureOnce() throws {
        let kept = LoomShaderState.keepsCaptures
        LoomShaderState.keepsCaptures = true
        defer { LoomShaderState.keepsCaptures = kept }
        let images = FakeImageSource()
        let (view, _) = try makeHostedView(Self.fixture("rust-blur-pictures"), state: [:], size: CGSize(width: 100, height: 120), images: images)
        let shaders = pieces(try XCTUnwrap(Optional(view.renderer.root))).compactMap { ($0 as? LoomLayer)?.shader }
        XCTAssertEqual(shaders.map(\.captures), [1, 1, 1])
        XCTAssertTrue(shaders.allSatisfy { $0.lastCapture.flatMap { NSBitmapImageRep(cgImage: $0).colorAt(x: 4, y: 4) }?.alphaComponent == 1 })
        func deliver(_ name: String, _ image: CGImage?, _ counts: [Int]) {
            images.loads.filter { $0.name == name }.forEach { $0.update(image, false) }
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
            XCTAssertEqual(shaders.map(\.captures), counts)
        }
        deliver("peer:1", FakeImageSource.image("first"), [2, 1, 1])
        deliver("peer:1", FakeImageSource.image("first"), [2, 1, 1])
        deliver("peer:1", FakeImageSource.image("second"), [3, 1, 1])
        deliver("peer:2", FakeImageSource.image("mask"), [3, 2, 2])
        deliver("peer:1", nil, [4, 2, 2])
    }

    func testScrollingKeepsTheContentsOfBlurredBadges() throws {
        let (view, _) = try makeHostedView(Self.fixture("rust-redraw"), state: [:], size: CGSize(width: 120, height: 180), images: FakeImageSource())
        let root = try XCTUnwrap(Optional(view.renderer.root)), scroll = try XCTUnwrap(view.firstScroll())
        func step(_ y: CGFloat, wait: TimeInterval = 0.016) {
            scrollAndFlush(view, scroll, to: y)
            XCTAssertEqual(view.pageRect("badge1", skipHidden: false, layoutOnly: true)?.minY, 60 - y)
            LoomShaders.refresh()
            RunLoop.main.run(until: Date().addingTimeInterval(wait))
        }
        step(12, wait: 0.2)
        let redraws = RedrawCounter(root), draws = LoomShaders.drawCount
        for i in 1...60 { step(12 + CGFloat(min(i, 60 - i)) / 2); redraws.sample(root) }
        XCTAssertEqual(redraws.count, 0); XCTAssertEqual(LoomShaders.drawCount, draws)
        set("tint", .string("#d08020"), in: view)
        step(12, wait: 0.2)
        let recolored = LoomShaders.drawCount
        XCTAssertGreaterThan(recolored, draws)
        set("shift", .int(6), in: view)
        step(12, wait: 0.2)
        XCTAssertGreaterThan(LoomShaders.drawCount, recolored)
    }

    func testPagesOutOfSightWaitForTheScrollAndCatchUpWhenShown() throws {
        let source = "state rows = 1\nScrollView { List(spacing: 0) { for i in range(rows) key i { Rect().frame(height: 40) }.rowHeight(40) } }"
        let (chat, _) = try makeHostedView(source, state: ["rows": .int(100)], size: CGSize(width: 200, height: 120))
        let (hidden, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120))
        let detached = openPage(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 200, height: 120))
        hidden.isHidden = true; detached.updateNow()
        let scroll = try XCTUnwrap(chat.firstScroll())
        func turn(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }
        func waiting(_ view: LoomMacPageView) -> Bool { view.hasPendingUpdate }
        chat.scrollWheel(with: wheel(dy: -40, phase: 1), at: CGPoint(x: 80, y: 60))
        for view in [chat, hidden, detached] { view.set("rows", .int(200)) }
        turn(0.02)
        XCTAssertFalse(waiting(chat)); XCTAssertTrue(waiting(hidden)); XCTAssertTrue(waiting(detached))
        hidden.isHidden = false
        XCTAssertFalse(waiting(hidden)); XCTAssertTrue(waiting(detached)); XCTAssertEqual(hidden.value(of: "rows"), .int(200))
        turn(0.4)
        XCTAssertFalse(waiting(detached))
        hidden.isHidden = true; hidden.set("rows", .int(300)); turn(0.02)
        XCTAssertFalse(waiting(hidden))
    }

    func testConditionalMediaOnlyNeedsAHostWhenItsRustRowAppears() throws {
        let source = "state ready = false\nstate shown = false\nstate dimmed = true\nScrollView { List(spacing: 0) { for i in range(200) key i { ZStack { if shown && i == 5 { Media(ready ? \"test\" : \"next\").frame(width: 70, height: 30).opacity(ready ? 1 : 0.5).id(\"slot\") } }.opacity(ready || !dimmed ? 1 : 0.5).frame(height: 40).fillWidth() }.rowHeight(40) } }"
        var available = true, ready: Value?
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120), media: { _, _ in available ? EmptyControl(layerBacked: true, followsOpacity: true) : nil })
        view.onUpdate = { [weak view] _ in ready = view?.value(of: "ready") }
        view.set("ready", .bool(true)); view.updateNow(); flush(view)
        XCTAssertEqual(ready, .bool(true))
        let scroll = try XCTUnwrap(view.firstScroll()); scrollAndFlush(view, scroll, to: 200)
        XCTAssertTrue(view.session.hasDeferredRust); XCTAssertEqual(realizedCount(in: view), 0)
        set("shown", .bool(true), in: view)
        XCTAssertEqual(natives(view).first?.frame.size, CGSize(width: 70, height: 30)); XCTAssertTrue(view.session.hasDeferredRust); XCTAssertEqual(realizedCount(in: view), 0)
        let control = try XCTUnwrap(view.slots.elements.first?.renderObject as? LoomNativeControl)
        view.publish("ready", .bool(false)); view.updateNow(); flush(view)
        XCTAssertTrue((view.slots.elements.first?.renderObject as? LoomNativeControl) === control); XCTAssertEqual(view.slots.elements.first?.style.image, "next")
        XCTAssertTrue(view.nativeView(id: "slot") === control.view)
        XCTAssertEqual(control.view.layer?.opacity, 0.25)
        set("dimmed", .bool(false), in: view)
        XCTAssertTrue((view.slots.elements.first?.renderObject as? LoomNativeControl) === control)
        XCTAssertEqual(control.view.layer?.opacity, 0.5)
        scrollAndFlush(view, scroll, to: 180)
        XCTAssertEqual(natives(view).first?.frame.minY, 25); XCTAssertEqual(realizedCount(in: view), 0)
        set("shown", .bool(false), in: view); XCTAssertTrue(natives(view).isEmpty); XCTAssertNil(view.nativeView(id: "slot"))
        view.updateNow(); flush(view); XCTAssertTrue(view.session.hasDeferredRust)
        available = false; set("shown", .bool(true), in: view); XCTAssertTrue(natives(view).isEmpty)
        available = true; view.updateNow(); flush(view)
        XCTAssertEqual(natives(view).first?.frame.minY, 25)
    }

    func testPinnedLivePhotosAndTheEditorKeepTheirPageInRust() throws {
        let size = CGSize(width: 200, height: 160)
        let make = { [self] (rust: Bool) throws -> (LoomMacPageView, LoomMacPageView, [String: LoomViewSlot]) in
            let slots = try ["live:0", "live:10", "live:30", "composer:field"].reduce(into: [String: LoomViewSlot]()) {
                $0[$1] = LoomViewSlot(openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false))
            }
            let (list, _) = try makeHostedView("ScrollView { List(spacing: 0) { for i in range(200) key i { Rect().frame(height: 30 + i % 3) }.rowHeight(30 + i % 3) } }", state: [:], size: size)
            let (page, _) = try makeHostedView(Self.fixture("media-slot-pinned"), state: [:], size: size, media: { e, _ in slots[e.image] })
            page.pinRows(to: list)
            return (list, page, slots)
        }
        let (rows, page, actual) = try make(true)
        let pinned: [[String: CGRect]] = try swiftDrawing("pinned")
        XCTAssertEqual(pinned.count, 60)
        for step in 0..<60 {
            let lift = step / 20 * 7
            if step % 20 == 0 { page.publish("lift", .int(lift)); page.updateNow() }
            scrollAndFlush(rows, try XCTUnwrap(rows.firstScroll()), to: CGFloat(step * 31)); flush(page)
            XCTAssertEqual(actual.mapValues { $0.view.frame }, pinned[step], "at \(step * 31)")
            XCTAssertEqual(actual["composer:field"]?.view.frame.minY, CGFloat(120 - lift))
        }
        XCTAssertGreaterThan(Set(actual.values.map(\.view.frame.minY)).count, 2); XCTAssertTrue(page.session.hasDeferredRust)
        XCTAssertEqual(page.text.layouts, 0); XCTAssertEqual(page.session.hasDeferredRust, true)
    }

    func testSlotsInScrollsAndClipsStayWithRust() throws {
        let frames: [[CGRect]] = try swiftDrawing("clip-frames"), hitsByStep: [[String?]] = try swiftDrawing("clip-hits")
        let shown = try picturesFromSwift("clip")
        try withPageDisplay { rust in
            let slots = try ["card", "plain", "fixed", "over"].map { ($0, LoomViewSlot(openPage(document: try LoomCompiler.compile("Rect().fill(\"#ff0000\").fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false))) }
            let (view, window) = try makeHostedView(Self.fixture("media-slot-clipped"), state: [:], size: CGSize(width: 200, height: 160), media: { e, _ in slots.first { $0.0 == e.image }?.1 })
            for (step, offset) in [0, 15, 60, 118, 7].enumerated() {
                view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: CGFloat(offset), animated: false); flush(view)
                let hits = [CGPoint(x: 23, y: 62), CGPoint(x: 60, y: 90), CGPoint(x: 60, y: 10), CGPoint(x: 130, y: 90), CGPoint(x: 12, y: 153), CGPoint(x: 188, y: 8), CGPoint(x: 20, y: 143), CGPoint(x: 40, y: 143)].map { point in
                    let hit = window.contentView?.superview?.hitTest(view.convert(point, to: nil)); return slots.first { $0.1.view === hit }?.0
                }
                let now = (slots.map { view.convert($0.1.view.bounds, from: $0.1.view) }, hits, try picture(view))
                XCTAssertTrue(view.session.hasDeferredRust); XCTAssertEqual(view.text.layouts, 0)
                XCTAssertEqual(now.0[2], CGRect(x: 180, y: 2, width: 18, height: 18))
                XCTAssertEqual(now.0, frames[step], "\(offset)"); XCTAssertEqual(now.1, hitsByStep[step], "\(offset)")
                XCTAssertLessThan(try differing(now.2, shown[step]), 12, "\(offset)")
            }
        }
    }

    func testTokensAndASearchFieldAreEditedOnTheRustPage() throws {
        var values: [[Value?]] = [], pictures: [[NSBitmapImageRep]] = []
        try withPageDisplay { rust in
            let (view, _) = try makeHostedView(Self.fixture("token-field"), state: [:], size: CGSize(width: 260, height: 160))
            var seen: [Value?] = [], shown = [try picture(view)]
            func note() throws { view.updateNow(); flush(view); RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.6)); view.updateNow(); flush(view); seen += ["q", "removed", "count"].map { view.value(of: $0) }; shown.append(try picture(view)) }
                let target = try XCTUnwrap(view.automationElements.flatMap { view.automationElement("tokens", in: $0) }?.renderObject as? LoomRowReference)
                var token = view.session.handle?.observe([.string("tokenRect"), .list(target.handle), .int(2)])
                let bob = try XCTUnwrap(token?.rect())
            let cross = CGPoint(x: bob.maxX - 12, y: bob.midY)
            try mouse(view, .leftMouseDown, cross.x, cross.y); try mouse(view, .leftMouseUp, cross.x, cross.y); try note()
                view.insertText("ab", replacementRange: view.selectedRange())
                try note()
            view.publish("more", .bool(true)); try note()
            if rust { XCTAssertTrue(view.session.hasDeferredRust); XCTAssertEqual(view.text.layouts, 0) }
            seen += try ["tokens", "find"].map { .double(view.rect(of: try XCTUnwrap(view.element(id: $0))).width) }; XCTAssertEqual(seen.suffix(2), [.double(244), .double(244)]); try note()
            values.append(seen); pictures.append(shown)
        }
        XCTAssertEqual(values[0].map { String(describing: $0) }, try swiftDrawing(nextSample()))
        XCTAssertEqual(try XCTUnwrap(values.last).prefix(4), [.string(""), .int(2), .int(1), .string("ab")])
        let expected = try picturesFromSwift(drawingName)
        XCTAssertEqual(expected.count, pictures[0].count)
        for (index, pair) in zip(expected, pictures[0]).enumerated() { XCTAssertLessThan(try differing(pair.0, pair.1), 12, "\(index)") }
    }

    func testAFieldIsMadeOnceAndFoundUnderThePointerAfterOpening() throws {
        try withPageDisplay { rust in
            let view = openPage(document: try LoomCompiler.compile(Self.fixture("token-field")), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 400, height: 200), trust: .app), window = makeWindow(frame: view.frame)
            window.contentView = view; defer { window.close() }
            view.updateNow()
            let fields = view.elements(where: { $0.style.id == "tokens" })
            XCTAssertEqual(fields.count, 1)
            let target = try XCTUnwrap(view.automationElements.flatMap { view.automationElement("tokens", in: $0) }?.renderObject as? LoomRowReference)
            var token = view.session.handle?.observe([.string("tokenRect"), .list(target.handle), .int(1)])
            let chip = try XCTUnwrap(token?.rect())
            XCTAssertTrue(try XCTUnwrap(fields.first).frame.contains(CGPoint(x: chip.midX, y: chip.midY)))
            XCTAssertTrue(view.textInputResponder(id: "tokens") === view)
        }
    }

    func testSlotsUnderAPathADisabledPanelAndEachOtherLookAsInSwift() throws {
        var pictures: [[NSBitmapImageRep]] = []
        try withPageDisplay { _ in
            pictures.append(try ["ZStack { Media(\"#ff0000\").frame(width: 80, height: 80) }.clip().mask(path: \"M40 0L80 80L0 80Z\")",
                                 "ZStack { Media(\"#ff0000\").frame(width: 80, height: 60) }.disabled(true)",
                                 "ZStack { for c in [\"#ff0000\", \"#00ff00\", \"#0000ff\", \"#ffff00\"] { Media(c).frame(width: c == \"#ff0000\" ? 80 : c == \"#00ff00\" ? 60 : c == \"#0000ff\" ? 40 : 20, height: 60) } }"].map { source in
                let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 100, height: 100), media: { e, _ in
                    LoomViewSlot(openPage(document: try! LoomCompiler.compile("Rect().fill(\"\(e.image)\").fillWidth().fillHeight()"), frame: .zero, trust: .app))
                })
                for _ in 0 ..< 2 { view.updateNow(); flush(view) }
                XCTAssertTrue(view.session.hasDeferredRust)
                return try picture(view)
            })
        }
        let expected = try picturesFromSwift(drawingName)
        XCTAssertEqual(expected.count, pictures[0].count)
        for (index, pair) in zip(expected, pictures[0]).enumerated() { XCTAssertLessThan(try differing(pair.0, pair.1), 12, "\(index)"); XCTAssertGreaterThan(try differing(pair.0, pictures[0][(index + 1) % 3]), 100) }
    }

    func testAViewOfTheAppTakesItsOwnOpacityOnceAsInSwift() throws {
        final class Icon: EmptyControl { override func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { view.alphaValue = element.opacity } }
        let source = "state volume = 1.0\nZStack { ZStack { Media(\"on\").opacity(volume > 0 ? 1 : 0)\nMedia(\"off\").opacity(volume > 0 ? 0 : 1) }.opacity(0.5) }.frame(width: 60, height: 60)"
        try withPageDisplay { rust in
            for follows in [false, true] {
                let icons = ["on", "off"].map { ($0, Icon(layerBacked: true, followsOpacity: follows)) }
                let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 60, height: 60), media: { e, _ in icons.first { $0.0 == e.image }?.1 })
                for volume in [1.0, 0, 1] {
                    view.publish("volume", .double(volume)); view.updateNow(); flush(view); XCTAssertEqual(view.session.hasDeferredRust, rust)
                    XCTAssertEqual(icons.map { $0.1.view.layer?.opacity }, [volume, 1 - volume].map { Float($0 * (follows ? 0.5 : 1)) }, "rust \(rust) \(follows) \(volume)")
                }
            }
        }
    }

    func testSlotsInAPagerMoveWithItsPages() throws {
        try withPageDisplay { rust in
            let slots = try ["one", "two"].map { ($0, LoomViewSlot(openPage(document: try LoomCompiler.compile("Rect().fill(\"#ff0000\").fillWidth().fillHeight()"), frame: .zero, trust: .app))) }
            let source = "state page = 0\nZStack { Pager(selection: $page) { for tab in [\"one\", \"two\"] key tab { Media(tab).fillWidth().fillHeight().id(\"page.\" + tab) } }.fillWidth().fillHeight()\nMedia(\"\").frame(width: 10, height: 10) }.fillWidth().fillHeight()"
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120), media: { e, _ in slots.first { $0.0 == e.image }?.1 })
            func place(_ slot: Int) -> CGRect? { let shown = slots[slot].1.view; return shown.window == nil ? nil : view.convert(shown.bounds, from: shown) }
            for page in [0, 1, 0] {
                view.publish("page", .int(page)); view.updateNow(); flush(view)
                var way: [CGFloat] = []
                for _ in 0 ..< 60 where !rust || way.last != 0 { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)); view.updateNow(); flush(view); way.append(place(page)?.minX ?? .infinity) }
                XCTAssertEqual(place(page), CGRect(x: 0, y: 0, width: 200, height: 120)); XCTAssertNotEqual(place(1 - page)?.minX, 0)
                if rust, way.count > 1 { XCTAssertTrue(way.contains { abs($0) > 0 && abs($0) < 200 }) }
            }
            if rust { XCTAssertTrue(view.session.hasDeferredRust); XCTAssertEqual(view.text.layouts, 0) }
        }
    }

    func testAPluginThatOnlyListensLeavesTheListWithRustUntilItTakesAPress() throws {
        var renders = 0, scrolls = 0, moves = 0, holds = false
        let (view, _) = try makeHostedView(#"state count = 200\#nScrollView { List(spacing: 0) { for i in range(count) key i { Rect().frame(height: 40).id("row\(i)") }.rowHeight(40) } }"#, state: [:], size: CGSize(width: 200, height: 160))
        view.onUpdate = { _ in renders += 1 }
        view.followScrolls { scrolls += 1 }
        view.onHostPointerMove = { if $0 != nil { moves += 1 } }
        view.onHostPrimaryPointer = { _, _ in holds }
        view.publish("count", .int(300)); view.updateNow(); flush(view)
        XCTAssertEqual(renders, 1)
        scrollAndFlush(view, try XCTUnwrap(view.firstScroll()), to: 900)
        XCTAssertEqual(scrolls, 1)
        XCTAssertTrue(view.session.hasDeferredRust); XCTAssertEqual(view.text.layouts, 0); XCTAssertEqual(realizedCount(in: view), 0)
        let frame = try XCTUnwrap(view.pageRect("row23", skipHidden: false, layoutOnly: true))
        try mouse(view, .mouseMoved, frame.midX, frame.midY)
        XCTAssertEqual(moves, 1); XCTAssertEqual(view.text.layouts, 0); XCTAssertEqual(realizedCount(in: view), 0)
        try click(view, CGPoint(x: frame.midX, y: frame.midY))
        XCTAssertEqual(view.text.layouts, 0); XCTAssertEqual(realizedCount(in: view), 0)
        holds = true
        view.publish("count", .int(400)); view.updateNow(); flush(view)
        XCTAssertNotNil(view.session.handle)
        XCTAssertEqual(renders, 2)
    }

    func testLivePageOwnsLazyRowResourceLifetimes() throws {
        let functions = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("app.rowData", ["k"], kind: .pure, access: .app, summary: "")])])
        var active: [Value: LoomLazyRowLifetime] = [:], prepared = Set<LoomLazyRowLifetime>(), retired = Set<LoomLazyRowLifetime>()
        functions.implement("app.rowData") { args in
            XCTAssertNotNil(active[args[0]])
            return .string(args[0].text)
        }
        let source = "import app\nstate rows = []\nScrollView { List(spacing: 0) { for r in rows key r { Text(app.rowData(r)).frame(height: 40) }.rowHeight(40) } }"
        let frame = CGRect(x: 0, y: 0, width: 200, height: 160)
        var context = LoomUIContext(theme: .light, localize: { $0 }); context.libraries = functions
        let view = openPage(document: try LoomCompiler.compile(source, libraries: functions), context: context, initialState: ["rows": .list((0..<200).map(Value.int))], frame: frame, trust: .app, rendersInitially: false)
        XCTAssertTrue(view.bindRowResources(prepare: { life, item in
            XCTAssertEqual(life.key, item); XCTAssertTrue(prepared.insert(life).inserted); active[item] = life
        }, retire: { life in
            XCTAssertTrue(retired.insert(life).inserted); if active[life.key] === life { active[life.key] = nil }
        }))
        let window = makeWindow(view); windows.append(window); window.orderFrontRegardless()
        view.updateNow(); flush(view)
        XCTAssertNotNil(active[.int(0)])
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 4000, animated: false); flush(view)
        XCTAssertNotNil(active[.int(100)]); XCTAssertNil(active[.int(0)]); XCTAssertTrue(view.session.hasDeferredRust); XCTAssertEqual(realizedCount(in: view), 0)
        XCTAssertFalse(retired.isEmpty); XCTAssertLessThan(active.count, 40)
    }

    func testRaisedRustPlanePlacesTheDropShieldFromItsLiveFrame() throws {
        let source = "state visible = true\nstate payload = []\nZStack(alignment: .topLeading) { Rect().fillWidth().fillHeight().belowNatives()\n if visible { Rect().frame(width: 85, height: 40).margin(leading: 12, top: 20).aboveNatives().dropKinds(\"files\").onDrop { payload = files }.id(\"zone\") } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 120))
        let zone = try XCTUnwrap(view.pageRect(id: "zone"))
        XCTAssertEqual(view.element(id: "zone")?.frame, zone)
        XCTAssertTrue(view.session.hasDeferredRust)
        XCTAssertTrue(view.registeredDraggedTypes.contains(.fileURL))
        view.publish("visible", .bool(false)); view.updateNow(); flush(view)
        XCTAssertNil(view.pageRect(id: "zone"))
        XCTAssertTrue(view.session.hasDeferredRust)
        view.setFrameSize(CGSize(width: view.bounds.width + 40, height: view.bounds.height + 20)); view.updateNow(); flush(view)
        XCTAssertEqual(view.display.upperRoot.frame.size, view.bounds.size)
    }

    func testLazyPointerRoutesHoverAndPressToTheVisibleRustRow() throws {
        let source = try Self.fixture("rust-page-pointer-rows")
        for document in [source, "meta hitTestDepthContainer = \"rowStack\"\n\(source).id(\"rowStack\")"] {
            let hover = try XCTUnwrap(picturesFromSwift("hover-\(document == source)").first)
            try exercisePage(document) { page in
                scrollAndFlush(page, try XCTUnwrap(page.firstScroll()), to: 200)
                let frame = try XCTUnwrap(page.frame(ofElement: "row5"))
            XCTAssertTrue(page.hasControl(at: CGPoint(x: frame.midX, y: frame.midY)))
                var cursorRow: Value?
                page.pointerCursor = { [weak page] point in XCTAssertEqual(page?.runtime.value(of: "over"), .int(-1)); cursorRow = page?.renderedRow(at: point)?.key; return nil }
                try mouse(page, .mouseMoved, frame.midX, frame.midY)
                XCTAssertEqual(cursorRow, .int(5))
                XCTAssertEqual(page.runtime.value(of: "over"), .int(5))
                XCTAssertEqual(try differing(hover, picture(page)), 0)
            let point = CGPoint(x: frame.midX, y: frame.midY)
            var target = page.hitQuery("tap", point)
            let owner = try XCTUnwrap(target?.integer(8))
                try mouse(page, .leftMouseDown, frame.midX, frame.midY)
                XCTAssertEqual(page.runtime.value(of: "picked"), .int(5))
            var pressed = page.hitQuery("tap", point)
            XCTAssertEqual(pressed?.integer(8), owner)
                try mouse(page, .leftMouseUp, frame.midX, frame.midY)
                flush(page)
                XCTAssertEqual(page.runtime.value(of: "activations"), .int(1)); XCTAssertEqual(page.runtime.value(of: "phases"), .string("downup"))
                scrollAndFlush(page, try XCTUnwrap(page.firstScroll()), to: 240)
            var scrolled = page.hitQuery("tap", point)
            XCTAssertNotEqual(scrolled?.integer(8), owner)
                XCTAssertTrue(page.session.hasDeferredRust); XCTAssertEqual(realizedCount(in: page), 0)
            }
        }
    }

    func testASwiftTreeBuiltAfterTheRustPageIsLaidOutWhole() throws {
        let child = openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
        let control = LoomViewSlot(child)
        let (view, _) = try makeHostedView(Self.fixture("media-slot-late-size"), state: [:], size: CGSize(width: 200, height: 100), media: { e, _ in e.image == "history" ? control : nil })

        XCTAssertTrue(view.runtime.usesPlatformNodes)
        view.setFrameSize(CGSize(width: 220, height: 110)); view.updateNow(); flush(view)
        view.publish("size", .list([.int(180), .int(90)])); view.publish("member", .string("history")); view.updateNow(); flush(view)
        XCTAssertEqual(child.frame, CGRect(x: 0, y: 0, width: 180, height: 90))
        XCTAssertTrue(view.runtime.pageSession?.adoptFrames(view.runtime, placed: true) == true); flush(view)
        XCTAssertFalse(view.runtime.usesPlatformNodes)
        XCTAssertEqual(child.frame, CGRect(x: 0, y: 0, width: 180, height: 90))
        XCTAssertEqual(view.tree.children.first?.frame.size, CGSize(width: 180, height: 90))
    }

    func testTheHeightBesideAScrollIsCurrentInTheUpdateOfAnAttachedPage() throws {
        let (view, _) = try makeHostedView(Self.fixture("scroll-beside-growing-field"), state: [:], size: CGSize(width: 320, height: 300))
        view.updateNow()
        var heights: [CGFloat] = []
        view.onUpdate = { [unowned view] _ in heights.append(view.firstScroll().map { view.bounds.height - $0.frame.height } ?? 0) }
        view.set("field", .int(55))
        view.updateNow()
        XCTAssertEqual(Set(heights), [115])
        view.setFrameSize(CGSize(width: 320, height: 315))
        XCTAssertEqual(view.firstScroll().map { view.bounds.height - $0.frame.height }, 115)
        view.updateNow()
        XCTAssertEqual(Set(heights), [115])
    }

    func testAPageThatResizesItsHostWhileItUpdatesIsLaidOutAtTheNewSize() throws {
        let (view, _) = try makeHostedView(Self.fixture("scroll-beside-growing-field"), state: [:], size: CGSize(width: 320, height: 300))
        view.updateNow()
        view.onUpdate = { [unowned view] _ in
            guard let scroll = view.firstScroll() else { return }
            let height = view.bounds.height - scroll.frame.height + scroll.contentSize.height
            if view.frame.height != height { view.setFrameSize(CGSize(width: 320, height: height)) }
        }
        for field in [55, 72, 89, 40] {
            view.set("field", .int(field))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            XCTAssertEqual(view.frame.height, CGFloat(field) + 260)
            XCTAssertEqual(view.tree.frame.size, view.bounds.size)
        }
    }

    func testAnAnimatedBoxKeepsItsNewSizeWhenThePageGrowsDuringTheAnimation() throws {
        let assumed = LoomFrameClock.assumeVisible
        defer { LoomFrameClock.assumeVisible = assumed }
        LoomFrameClock.assumeVisible = true
        let (view, _) = try makeHostedView(Self.fixture("animated-box-in-growing-page"), state: [:], size: CGSize(width: 320, height: 300))
        view.updateNow()
        view.onUpdate = { [unowned view] _ in
            guard let scroll = view.firstScroll() else { return }
            let height = view.bounds.height - scroll.frame.height + scroll.contentSize.height
            if view.frame.height != height { view.setFrameSize(CGSize(width: 320, height: height)) }
        }
        for field in [57, 74, 91, 40] {
            view.set("field", .int(field))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.5))
            for id in ["box", "inner"] {
                let layer = try XCTUnwrap(view.attachmentLayers(id: id).first), frame = layer.convert(layer.bounds, to: view.layer)
                XCTAssertEqual(layer.bounds.height, CGFloat(field), "\(id) \(field)")
                XCTAssertEqual(frame.maxY, view.bounds.height - 8, "\(id) \(field)")
            }
        }
    }

    func testMediaSizedBeforeJoiningTheWindowKeepsItsBounds() throws {
        for (fixture, rows) in [("media-slot-before-window", false), ("media-slot-beside-rows", false), ("media-slot-beside-rows", true)] {
            var mounts = 0
            let (view, _) = try makeHostedView(Self.fixture(fixture), state: [:], size: CGSize(width: 360, height: 480), configure: { view in
                if rows { view.set("ready", .bool(true)) }
                view.updateNow()
            }, media: { _, _ in mounts += 1; return EmptyControl(layerBacked: true) })
            XCTAssertEqual(mounts, 1, fixture)
            XCTAssertTrue(view.session.hasDeferredRust, fixture)
                XCTAssertEqual(view.slots.elements.count, 1, fixture)
            XCTAssertEqual(natives(view).count, 1, fixture)
            XCTAssertEqual(natives(view).first?.frame, view.bounds.insetBy(dx: 24, dy: 24), fixture)
        }
    }

    func testNamedMediaSlotsSurviveEveryTurnBetweenRustAndSwift() throws {
        let child = openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
        let aux = openPage(document: child.runtime.document, frame: .zero, trust: .app, rendersInitially: false)
        let control = LoomViewSlot(child), extra = LoomViewSlot(aux)
        let (view, _) = try makeHostedView(Self.fixture("media-slot-placement"), state: [:], size: CGSize(width: 200, height: 100), media: { e, _ in e.image == "history" ? control : e.image == "aux" ? extra : nil })
        for width in [110, 120, 130, 140, 150] {
            view.publish("width", .int(width)); view.updateNow(); flush(view)
            XCTAssertTrue(view.session.hasDeferredRust)
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: CGFloat(width), height: 32))
            XCTAssertGreaterThan(try XCTUnwrap(view.subviews.firstIndex(of: child)), try XCTUnwrap(view.subviews.firstIndex(of: aux)))

            XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true)); flush(view)
            XCTAssertEqual(view.tree.descendant(id: "history")?.frame, child.frame)
            XCTAssertTrue(child.superview === view && aux.superview === view)
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: CGFloat(width), height: 32))
            XCTAssertEqual(aux.frame, CGRect(x: 170, y: 50, width: 15, height: 12))
        }
    }

    func testATabGroupDrawnByRustKnowsItsAreaAndTakesThePress() throws {
        LoomTabGroup.install()
        let (view, window) = try makeHostedView(Self.fixture("rust-tab-group"), state: [:], size: CGSize(width: 240, height: 60))
        XCTAssertTrue(view.session.handle != nil)
        XCTAssertEqual(view.pageRect(id: "tabs"), CGRect(x: 20, y: 6, width: 200, height: 48))
        view.allowsHitTest = { [weak view] in view?.pageRect(id: "tabs")?.contains($0) == true }
        for (type, press) in [(NSEvent.EventType.leftMouseDown, view.mouseDown), (.leftMouseUp, view.mouseUp)] {
            let point = view.convert(NSPoint(x: 170, y: 30), to: nil)
            XCTAssertTrue(window.contentView?.superview?.hitTest(point) === view)
            press(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        }
        XCTAssertEqual(view.value(of: "picked"), .int(1))
    }

    func testAColumnInsertedAtAnyMomentStaysInTheWindow() throws {
        let steps: [(String, (LoomMacPageView) -> Void)] = [
            ("wake", { _ = $0.readElements() }), ("render", { $0.updateNow() }), ("sync", { self.flush($0) }),
            ("resize", { $0.setFrameSize(CGSize(width: $0.frame.width + 10, height: $0.frame.height)) }),
            ("force", { $0.updateNow() }), ("display", { $0.window?.displayIfNeeded() }),
        ]
        for (first, before) in steps { for (second, after) in steps { for (third, last) in steps {
            let split = LoomSplit(frame: CGRect(x: 0, y: 0, width: 900, height: 500)), window = makeWindow(split.view)
            window.orderFrontRegardless(); windows.append(window)
            split.setRange(min: 300, max: 2000, state: .dual)
            let list = SplitTestPane(), chat = SplitTestPane(), folders = SplitTestPane()
            split.insert(pane: list, min: 300, max: 300)
            split.insert(pane: chat, min: 380, max: 2000)
            let host = try XCTUnwrap(split.view as? LoomMacPageView)
            split.layout()
            flush(host)
            before(host)
            split.insert(pane: folders, min: 90, max: 90, at: 0)
            split.setSidebarAccessory(pane: folders, trails: false, width: 90, collapsedWidth: 90)
            after(host)
            split.layout()
            last(host)
            flush(host)
            for pane in [folders, list, chat] { XCTAssertTrue(pane.splitPaneView.superview === split.view, "\(first) \(second) \(third) \(pane === folders ? "folders" : pane === list ? "list" : "chat")") }
            XCTAssertEqual(folders.splitPaneView.frame.width, 90, "\(first) \(second) \(third)")
            window.close(); windows.removeAll()
        } } }
    }

    func testTheLivePagePlacesAndRetiresItsNamedMediaSlot() throws {
        let source = try Self.fixture("media-slot-placement")
        try withPageDisplay { mode in
            let child = openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
            let aux = openPage(document: child.runtime.document, frame: .zero, trust: .app, rendersInitially: false)
            let control = LoomViewSlot(child), extra = LoomViewSlot(aux)
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 100), media: { e, _ in e.image == "history" ? control : e.image == "aux" ? extra : nil })
            XCTAssertTrue(child.superview === view && aux.superview === view)
            XCTAssertEqual(view.accessibilityChildren()?.compactMap { $0 as? LoomMacPageView }, [child, aux])
            XCTAssertEqual(aux.frame, CGRect(x: 170, y: 50, width: 15, height: 12))
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: 90, height: 32))
            if mode { XCTAssertTrue(view.session.hasDeferredRust) }

            view.publish("width", .int(140)); view.updateNow(); flush(view)
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: 140, height: 32))
            XCTAssertGreaterThan(try XCTUnwrap(view.subviews.firstIndex(of: child)), try XCTUnwrap(view.subviews.firstIndex(of: aux)))
            if mode { XCTAssertTrue(view.session.hasDeferredRust) }
            view.publish("member", .string("")); view.updateNow(); flush(view)
            XCTAssertNil(child.superview)
            XCTAssertEqual(view.accessibilityChildren()?.compactMap { $0 as? LoomMacPageView }, [])
            XCTAssertTrue(natives(view).isEmpty && aux.superview == nil)
            if mode { XCTAssertTrue(view.session.hasDeferredRust) }
            view.publish("member", .string("history")); view.updateNow()
            XCTAssertTrue(child.superview === view && aux.superview === view)
            view.childDocuments["detail"] = LoomChildDocument(document: child.runtime.document)
            view.publish("member", .string("detail")); view.updateNow(); flush(view)
            XCTAssertNil(child.superview)
            XCTAssertTrue(view.childView(id: "detail")?.isDescendant(of: view) == true && aux.superview === view)
        }
    }

    func testRustOpeningBuildsOnlyItsPlatformScrollHandles() throws {
        let source = try Self.fixture("platform-scroll-eager")
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 210, height: 120))
        let scroll = try XCTUnwrap(view.firstScroll()), list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        view.runtime.refreshEnvironment()
        XCTAssertTrue(view.runtime.usesPlatformNodes); XCTAssertNotNil(view.pageRect("badge7", skipHidden: false, layoutOnly: true))
        XCTAssertNil(view.element(id: "badge7"))
        XCTAssertEqual(realizedCount(in: view), 0)
        view.scroll(scroll, toOffset: 300, animated: false)
        XCTAssertEqual(scroll.scrollOffset.y, 300)
        _ = view.readElements()
        XCTAssertTrue(view.firstScroll() === scroll)
        XCTAssertTrue(view.runtime.lazyForEaches.first === list)
        XCTAssertNotNil(view.element(id: "badge7"))
        XCTAssertEqual(scroll.scrollOffset.y, 300)
    }

    func testARoundVideoLayerIsCutRound() throws {
        try withPageDisplay { isOn in
            let face = TestPlayer(key: "face")
            let source = #"ZStack { Media("face").frame(width: 36, height: 36).cornerRadius(18, curve: "continuous").clip().id("face") }"#
            let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 100, height: 100), layers: { _ in face })
            XCTAssertEqual(view.session.hasDeferredRust, isOn)
            let cut = sequence(first: face.layer, next: \.superlayer).prefix(4).first { $0.cornerRadius == 18 && $0.masksToBounds }
            XCTAssertEqual(cut?.bounds.size, CGSize(width: 36, height: 36), "Rust \(isOn)")
        }
    }

    func testScaledAncestorsDoNotReturnUnscaledControlBounds() throws {
        let source = #"VStack { Rect().frame(width: 60, height: 20).id("child") }.scale(0.5)"#
        let size = CGSize(width: 300, height: 240)
        let expected: CGRect = try swiftDrawing("scaled")
        let (page, _) = try makeHostedView(source, state: [:], size: size)
        XCTAssertTrue(page.session.hasDeferredRust)
        XCTAssertNil(page.pageRect("child", skipHidden: false, layoutOnly: true))
        XCTAssertEqual(page.frame(ofElement: "child"), expected)
        XCTAssertTrue(page.session.hasDeferredRust)
    }

    func testTheHostHearsTheNewHeightOfAListThatRustLaidOut() throws {
        let (view, _) = try makeHostedView("state rows = []\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 30) } } }.id(\"list\")", state: [:], size: CGSize(width: 200, height: 60))
        var heights: [CGFloat] = []; view.onUpdate = { [unowned view] _ in heights.append(view.firstScroll()?.contentSize.height ?? -1) }
        for count in [4, 9] { view.publish("rows", .list((0 ..< count).map(Value.int))); view.updateNow(); flush(view); view.updateNow(); XCTAssertEqual(heights.last, CGFloat(count * 30)) }
        for (count, theme) in [(18, LoomTheme.light), (6, .dark)] {
            apply(theme, to: view)
            view.publish("rows", .list((0 ..< count).map(Value.int))); view.updateNow()
            view.updateNow(); flush(view)
            XCTAssertEqual(heights.last, CGFloat(count * 30))
            XCTAssertTrue(view.element(id: "list") === view.firstScroll())
        }
    }

    func testAHostedViewFollowsAJumpOfItsPage() throws {
        let source = "ScrollView { VStack(spacing: 0) { Rect().frame(height: 100); Media(\"test\").frame(width: 70, height: 30); Rect().frame(height: 400); Rect().frame(height: 30).id(\"target\"); Rect().frame(height: 400) } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 500), media: { _, _ in EmptyControl() }), hosted = try XCTUnwrap(natives(view).first)
        XCTAssertEqual(hosted.frame.minY, 100); XCTAssertTrue(view.reveal(id: "target", animated: false, flash: false)); flush(view)
        let offset = try XCTUnwrap(view.firstScroll()).scrollOffset.y; XCTAssertGreaterThan(offset, 30); XCTAssertEqual(view.convert(hosted.bounds, from: hosted).minY, 100 - offset)
    }

    func testAHostedViewFadesWithEveryViewAroundIt() throws {
        let slot = { (name: String) in "Media(\"\(name)\").frame(width: 40, height: 40)" }
        let source = """
        state a = 1\nstate b = 1\nstate own = 1\non fade(to) { withAnimation(0.4) { a = to } }
        VStack(spacing: 0) { ZStack { ZStack { \(slot("one")).opacity(own) }.opacity(a) }.opacity(b); ScrollView { VStack(spacing: 0) { ZStack { \(slot("two")) }.opacity(a); \(slot("three")).opacity(own); Rect().frame(height: 300) } }.frame(height: 100).opacity(b); \(slot("own")); ZStack { \(slot("top")) }.opacity(a).aboveNatives() }
        """
        func play(_ isRust: Bool) throws -> [String] {
            try withWindows {
                var made: [String: NSView] = [:]
                let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 100, height: 240), media: { element, _ in let control = EmptyControl(layerBacked: true, followsOpacity: true); made[element.image ?? ""] = control.view; return control })
                XCTAssertEqual(view.session.handle != nil, isRust)
                func seen(_ layer: CALayer?) -> Float { sequence(first: layer, next: { $0?.superlayer }).prefix { $0 != nil && $0 !== view.layer }.reduce(1) { $0 * ($1?.presentation()?.opacity ?? $1?.opacity ?? 1) } }
                func look(_ step: String) -> String { view.updateNow(); flush(view); return step + ["one", "two", "three", "own", "top"].map { String(format: " %.2f", seen(made[$0]?.layer)) }.joined() + (made["one"].map { view.hitTest(view.convert(CGPoint(x: 50, y: 20), to: view.superview)) === $0 } == true ? " hit" : "") }
                made["own"]?.layer?.opacity = 0.7; var steps = [look("start")]
                for (name, value) in [("a", 0.0), ("a", 1), ("b", 0.5), ("a", 0.5), ("own", 0.5), ("own", 0), ("b", 1), ("own", 1), ("a", 1)] { view.publish(name, .double(value)); steps.append(look("\(name) \(value)")) }
                XCTAssertTrue(view.handle("fade", [.double(0)])); var between = 0
                for _ in 0 ..< 12 { _ = look(""); if case 0.05 ..< 0.95 = seen(made["one"]?.layer) { between += 1 }; RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)) }
                steps += [look("faded"), "between \(between > 2)"]
                return steps
            }
        }
        let rust = try play(true)
        XCTAssertEqual(rust, try swiftDrawing("fade"))
        XCTAssertEqual(rust.filter { $0.hasSuffix(" hit") }.count, rust.count - 1, "\(rust)")
    }

    func testARevealAskedBeforeItsRowExistsComesWithTheRow() throws {
        let source = "state rows = []\nScrollView { VStack(spacing: 0) { for row in rows key row { Rect().frame(height: 30).id(\"r\" + str(row)) } } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 90))
        view.revealWhenReady(id: "r30", flash: false); view.publish("rows", .list((0 ..< 60).map(Value.int))); view.updateNow()
        let end = Date(timeIntervalSinceNow: 2); while view.firstScroll()?.scrollOffset.y == 0, Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertGreaterThan(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 0)
    }

    func testACallBarWaveIsDrawnOnTheRustPageAndKeepsItsMotion() throws {
        let (view, _) = try makeHostedView("state level = 0\nZStack { GlassWave(level: level, max: 1.5, rest: 32, colors: [\"#33c659\", \"#0078ff\"], flat: false).frame(width: 200, height: 80); Text(\"02:14\") }", state: [:], size: CGSize(width: 200, height: 80))
        let root = view.content
        let shapes = pieces(root).flatMap { [$0, $0.mask].compactMap { $0 as? CAShapeLayer } }
        let paths = shapes.compactMap(\.path); XCTAssertFalse(paths.isEmpty)
        var now = Date().timeIntervalSince1970
        view.publish("level", .double(1)); view.updateNow(); flush(view)
        for isActive in [true, false, true] {
            hold(LoomPlatformView.appIsActive, { isActive }) { LoomPlatformView.appIsActive = $0 }
            NotificationCenter.default.post(name: NSApplication.didBecomeActiveNotification, object: nil); flush(view); XCTAssertEqual(view.frameClock.subscriberCount, isActive ? 1 : 0)
            let still = shapes.compactMap(\.path)
            now += 0.25
            _ = view.display.advance(to: now)
            flush(view)
            XCTAssertEqual(shapes.compactMap(\.path) != still, isActive)
        }
        XCTAssertTrue(shapes.contains { $0.superlayer != nil }); XCTAssertNotEqual(shapes.compactMap(\.path), paths)
    }

    func testTheHostTurnsTheGlassOfAWaveOff() throws {
        for isOn in [true, false] {
            hold(LoomGlassWaves.enabled, { isOn }) { LoomGlassWaves.enabled = $0 }
            let (view, _) = try makeHostedView("GlassWave(level: 1, rest: 32, seed: 5).frame(width: 200, height: 80)", state: [:], size: CGSize(width: 200, height: 80))
            let layers = pieces(try XCTUnwrap(Optional(view.renderer.root)))
            XCTAssertGreaterThan(layers.count, 1)
            XCTAssertEqual(layers.contains { $0.compositingFilter as? String == "multiplyBlendMode" }, isOn && LoomGlassWaves.available, "\(isOn)")
        }
    }

    func testAPictureThatArrivesLaterIsShownWithoutTheSwiftRenderer() throws {
        let images = FakeImageSource(); images.synchronous = false
        let (view, _) = try makeHostedView("state n = 1\nImage(\"peer:\\(n)\").frame(width: 40, height: 40)", state: [:], size: CGSize(width: 60, height: 60), images: images)
        func shown(_ layer: CALayer) -> [CGImage] { (layer.contents.map { [$0 as! CGImage] } ?? []) + (layer.sublayers ?? []).flatMap(shown) }
        let root = try XCTUnwrap(Optional(view.renderer.root)), first = FakeImageSource.image("a"), old = try XCTUnwrap(images.loads.last); XCTAssertTrue(shown(root).isEmpty)
        old.update(first, false); XCTAssertTrue(shown(root).last === first)
        view.publish("n", .int(2)); view.updateNow(); flush(view); view.updateNow(); XCTAssertEqual(images.cancelled, ["peer:1"])
        let second = FakeImageSource.image("bb"); old.update(second, false); XCTAssertTrue(shown(root).last === first)
        XCTAssertEqual(images.loads.last?.name, "peer:2"); images.loads.last?.update(second, false); XCTAssertTrue(shown(root).last === second)
        images.ready = true; images.synchronous = true; view.publish("n", .int(3)); view.updateNow(); flush(view); view.updateNow()
        XCTAssertEqual(images.loads.filter { $0.name == "peer:3" }.count, 1)
    }

    func testTheRowUnderThePointerIsColouredOnTheRustPage() throws {
        let source = "state n = 0\nVStack(spacing: 0) { for i in range(0, 3) { HStack { Rect().fill(\"#0000ff\").frame(width: 12, height: 12); Text(\"row \\(i) \\(n)\") }.padding(4).fillWidth().hoverColor(\"#ff0000\").cornerRadius(6).onTap { n += 1 }.id(\"r\\(i)\") } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 90))
        func fills(_ layer: CALayer) -> [CALayer] { (layer.backgroundColor?.components == [1, 0, 0, 1] && layer.cornerRadius == 6 ? [layer] : []) + (layer.sublayers ?? []).flatMap(fills) }
        let root = try XCTUnwrap(view.layer), row = try XCTUnwrap(view.element(id: "r1")), frame = view.rect(of: row)
        try mouse(view, .mouseMoved, frame.midX, frame.midY, clicks: 0)
        XCTAssertEqual(view.isLive, true)
        let shown = fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }
        XCTAssertEqual(shown.map { view.renderer.root.convert($0.bounds, from: $0) }, [frame])
        view.runtime.set("n", .int(5)); view.updateNow(); flush(view)
        XCTAssertFalse(fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }.isEmpty)
    }

    private func withHostedPicture(_ body: (LoomMacPageView, @escaping (Bool, String) -> Void) throws -> Void) throws {
        let art = CALayer(), picture = CALayer(), hosted = LoomHostedArtwork(art, playsMedia: false)
        art.addSublayer(picture)
        let source = "state shown = true\nstate dashed = false\nstate count = 0\nZStack { if shown { Media(\"own:picture\").frame(width: 40, height: 40) }\nText(\"count \\(count)\")\nif dashed { Rect().border(.red, 2, dash: [4, 2]).frame(width: 40, height: 20) } }"
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 120, height: 80), layers: { $0.image == "own:picture" ? hosted : nil })
        try body(view) { shown, step in
            XCTAssertTrue(art.sublayers?.first === picture, "\(step): the layer of the host is empty")
            let above = Array(sequence(first: picture as CALayer, next: \.superlayer))
            XCTAssertEqual(above.contains { $0 === view.layer } && above.allSatisfy { $0.opacity > 0 && !$0.isHidden }, shown, step)
        }
    }

    func testLateHostedPictureFactoryReplacesTheMissingAnswerOnce() throws {
        var asks = 0
        let (view, _) = try makeHostedView(#"Media("still").frame(width: 40, height: 40)"#, state: [:], size: CGSize(width: 44, height: 44), layers: { _ in asks += 1; return nil })
        let picture = CALayer()
        view.hostedLayers = { _ in asks += 1; return LoomHostedArtwork(picture, playsMedia: false) }
        view.updateNow(); flush(view)
        XCTAssertEqual(view.isLive, true)
        XCTAssertNotNil(picture.superlayer)
        XCTAssertEqual(asks, 2)
    }

    func testHostedMediaDoesNotRequestSwiftDrawing() throws {
        try withHostedPicture { view, check in
            XCTAssertEqual(view.isLive, true)
            check(true, "opened")
        }
    }

    func testAHostedLayerComesBackWithItsPicture() throws {
        try withPageDisplay { isOn in
            try withHostedPicture { view, check in
                XCTAssertEqual(view.session.handle != nil, isOn)
                check(true, "opened, rust \(isOn)")
                for turn in 1 ... 2 {
                    view.runtime.set("shown", .bool(false)); view.updateNow(); flush(view); check(false, "left \(turn), rust \(isOn)")
                    view.runtime.set("shown", .bool(true)); view.updateNow(); flush(view); check(true, "back \(turn), rust \(isOn)")
                    view.runtime.set("count", .int(turn)); view.updateNow(); flush(view); check(true, "another value \(turn), rust \(isOn)")
                }
            }
        }
    }

    func testTheHandOverButtonsFollowsTheHostsSetting() throws {
        let old = LoomMacPageView.buttonPointer
        defer { LoomMacPageView.buttonPointer = old }
        try exercisePage(Self.fixture("rust-page-changing-width")) { page in
            let frame = try XCTUnwrap(page.frame(ofElement: "target"))
            let point = CGPoint(x: frame.midX, y: frame.midY)
            for hand in [false, true, false] {
                LoomMacPageView.buttonPointer = hand
                var cursor = page.session.handle?.observe([.string("cursor"), .double(point.x), .double(point.y), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
                XCTAssertEqual(cursor?.text(), hand ? "pointingHand" : "")
            }
        }
    }

    func testAHostedLayerStaysInTheRustPageWhenSwiftDrawsAgain() throws {
        try withHostedPicture { view, check in
            for turn in 1 ... 2 {
                view.needsLayout = true
                view.updateNow()
                flush(view)
                XCTAssertEqual(view.isLive, true); check(true, "drawn again \(turn)")
                view.runtime.set("count", .int(turn)); view.updateNow(); flush(view); check(true, "another value \(turn)")
            }
            view.runtime.set("dashed", .bool(true)); view.updateNow(); flush(view)
            XCTAssertEqual(view.session.handle != nil, false); check(true, "refused after it was drawn again")
        }
    }

    func testAHostedLayerIsSeenAfterARefusalAndAfterIt() throws {
        try withHostedPicture { view, check in
            view.runtime.set("dashed", .bool(true)); view.updateNow(); flush(view)
            XCTAssertEqual(view.session.handle != nil, false); check(true, "refused")
            view.runtime.set("count", .int(1)); view.updateNow(); flush(view); check(true, "refused, another value")
            view.runtime.set("dashed", .bool(false)); view.replaceTheme(.dark); view.updateNow(); flush(view)
            XCTAssertEqual(view.isLive, true); check(true, "live again")
        }
    }

    func testRaisedGridHeaderStaysAboveNativeMediaDuringScroll() throws {
        try withPageDisplay { _ in
            let scene = EmptyControl(layerBacked: true); scene.view.layer?.backgroundColor = NSColor.white.cgColor
            let (view, _) = try makeHostedView(Self.fixture("rust-raised-grid"), state: [:], size: CGSize(width: 400, height: 520), configure: {
                $0.aboveNativesInScrolls = true; $0.setScrollInsets(top: 56, bottom: 0)
            }, media: { _, _ in scene })
            XCTAssertTrue(view.session.hasDeferredRust)
            let scroll = try XCTUnwrap(view.firstScroll())
            for (i, offset) in [0, 60, 200, scroll.maxScrollOffset].enumerated() {
                scrollAndFlush(view, scroll, to: offset)
                let header = try LoomUITests.picture(of: XCTUnwrap(view.layer), CGRect(x: 0, y: 0, width: 384, height: 200), scale: 1)
                XCTAssertEqual(header, try swiftPixels("raised-\(i)", count: header.count), "offset \(offset)")
            }
            XCTAssertEqual(view.isLive, true)
            let root = try XCTUnwrap(Optional(view.renderer.root))
            scrollAndFlush(view, scroll, to: 0); scrollAndFlush(view, scroll, to: 4)
            for step in 1...60 {
                let old = pieces(root).map { ($0, $0.position, $0.bounds, $0.contents as AnyObject?) }
                scrollAndFlush(view, scroll, to: CGFloat(4 + step))
                XCTAssertEqual(old.filter { $0.0.bounds != $0.2 || $0.0.position != $0.1 }.count, 1)
                XCTAssertTrue(old.allSatisfy { $0.0.contents as AnyObject? === $0.3 })
            }
            XCTAssertEqual(scroll.scrollPosition, 64)
        }
    }

    private func redBox(in view: LoomMacPageView) throws -> CGRect {
        let width = Int(view.bounds.width), height = Int(view.bounds.height)
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        try XCTUnwrap(view.layer).render(in: context)
        let pixels = try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
        let red = (0 ..< width * height).filter { (at: Int) -> Bool in pixels[at * 4] > 200 && pixels[at * 4 + 1] < 60 && pixels[at * 4 + 2] < 60 }
        return red.reduce(CGRect.null) { (box: CGRect, at: Int) -> CGRect in box.union(CGRect(x: at % width, y: height - 1 - at / width, width: 1, height: 1)) }
    }

    func testAScrollDrawsAnElementWithAScrollPathInItsNewPlace() throws {
        let source = "ZStack(alignment: .topLeading) { ScrollView { VStack(spacing: 10) { for row in rows { Rect().background(\"#808080\").frame(height: 40).fillWidth() } } }.fillWidth().fillHeight() Rect().background(\"#ff0000\").frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5]) }.fillWidth().fillHeight()"
        let (view, _) = try makeHostedView("state rows = []\n" + source, state: ["rows": .list((0 ..< 40).map { .int($0) })], size: CGSize(width: 300, height: 240))
        let scroll = try XCTUnwrap(firstScroll(in: view.tree)), start = CGRect(x: 10, y: 100, width: 40, height: 20), middle = CGRect(x: 30, y: 50, width: 30, height: 15), end = CGRect(x: 50, y: 0, width: 20, height: 10)
        for (offset, box) in [(0.0, start), (100, middle), (200, end), (600, end), (100, middle), (0, start)] {
            view.scroll(scroll, toOffset: offset, animated: false); flush(view)
            XCTAssertEqual(try redBox(in: view), box, "scrolled by \(offset)")
        }
        XCTAssertEqual(view.isLive, true)
    }

    func testALayerUsedAgainKeepsNothingOfItsFormerElement() throws {
        let source = try Self.fixture("rust-page-reuse")
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 160))
        func show(_ step: Int) { view.runtime.set("step", .int(step)); view.updateNow(); flush(view) }
        XCTAssertTrue(view.isLive)
        show(1)
        let context = try XCTUnwrap(CGContext(data: nil, width: 200, height: 160, bitsPerComponent: 8, bytesPerRow: 800, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        view.layer?.render(in: context)
        let picture = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        let red = (0 ..< 160).reduce(0) { sum, y in sum + (0 ..< 200).filter { x in picture.colorAt(x: x, y: y).map { $0.redComponent > 0.9 && $0.greenComponent < 0.1 && $0.blueComponent < 0.1 } == true }.count }
        XCTAssertGreaterThan(red, 4000)
        show(2)
        let pin = try XCTUnwrap(view.attachmentLayer(id: "pin")), row = try XCTUnwrap(view.element(id: "row"))
        pin.transform = CATransform3DMakeTranslation(0, 60, 0)
        let moving = view.attachmentLayers(id: row.style.id), flight = CABasicAnimation(keyPath: "position.y")
        flight.duration = 30; flight.isAdditive = true; flight.fromValue = 60; flight.toValue = 0
        XCTAssertFalse(moving.isEmpty)
        moving.forEach { $0.add(flight, forKey: "flight") }
        CATransaction.flush()
        show(3)
        let shown = try ["first", "second"].flatMap { id in
            let element = try XCTUnwrap(view.element(id: id))
            return view.attachmentLayers(id: element.style.id).flatMap(pieces)
        }
        XCTAssertGreaterThan(shown.count, 1)
        XCTAssertTrue(shown.allSatisfy { CATransform3DIsIdentity($0.transform) && ($0.animationKeys() ?? []).isEmpty })
    }

    private func withPicture(_ body: (LoomMacPageView, FakeImageSource, () throws -> CALayer) throws -> Void) throws {
        let images = FakeImageSource(), source = "state name = \"peer:1\"\nstate side = 40\nZStack(alignment: .topLeading) { ZStack { Image(name).fillWidth().fillHeight() }.frame(width: side, height: side) }.fillWidth().fillHeight()"
        images.synchronous = false
        func picture(in layer: CALayer) -> CALayer? {
            guard !layer.isHidden, layer.opacity > 0 else { return nil }
            return LoomMacKeptPaint(layer) is ArrivingPicture ? layer : layer.sublayers?.lazy.compactMap(picture).first
        }
        let (view, _) = try makeHostedView(source, state: [:], size: CGSize(width: 200, height: 200), images: images)
        XCTAssertEqual(view.isLive, true)
        try body(view, images) { try XCTUnwrap(picture(in: try XCTUnwrap(view.layer))) }
    }

    private func set(_ name: String, _ value: Value, in view: LoomMacPageView) { view.runtime.set(name, value); view.updateNow(); flush(view) }

    func testAResizedPictureStaysVisibleUntilItsNewSizeArrives() throws {
        try withPicture { view, images, picture in
            func shows(_ image: CGImage) throws -> Bool { try picture().contents as AnyObject? === image }
            let first = try picture(), small = try XCTUnwrap(images.loads.last), old = FakeImageSource.image("small"), late = FakeImageSource.image("late picture"), fresh = FakeImageSource.image("large picture")
            XCTAssertEqual(small.size, CGSize(width: 40, height: 40))
            small.update(old, false)
            XCTAssertTrue(try shows(old))

            set("side", .int(80), in: view)
            let large = try XCTUnwrap(images.loads.last)
            XCTAssertEqual(large.size, CGSize(width: 80, height: 80))
            XCTAssertTrue(try shows(old), "the old picture is gone before the larger one is there")
            XCTAssertEqual(try picture().bounds.size, CGSize(width: 80, height: 80))
            small.update(late, false)
            XCTAssertTrue(try shows(old))
            large.update(fresh, false)
            XCTAssertTrue(try shows(fresh))
            small.update(late, false)
            XCTAssertTrue(try shows(fresh))

            set("side", .int(60), in: view)
            XCTAssertTrue(try shows(fresh), "the old picture is gone before the smaller one is there")
            XCTAssertEqual(try picture().bounds.size, CGSize(width: 60, height: 60))
            XCTAssertEqual(images.loads.last?.size, large.size)
            XCTAssertTrue(try picture() === first)
        }
    }

    func testAnotherPictureInTheSamePlaceDoesNotShowTheOldOne() throws {
        for side in [40, 80] {
            try withPicture { view, images, picture in
                let one = try XCTUnwrap(images.loads.last), two = FakeImageSource.image("picture two")
                one.update(FakeImageSource.image("one"), false)
                XCTAssertNotNil(try picture().contents)
                view.runtime.set("side", .int(side)); set("name", .string("peer:2"), in: view)
                let next = try XCTUnwrap(images.loads.last)
                XCTAssertEqual(next.name, "peer:2")
                XCTAssertNil(try picture().contents)
                one.update(FakeImageSource.image("late picture"), false)
                XCTAssertNil(try picture().contents)
                next.update(two, false)
                XCTAssertTrue(try picture().contents as AnyObject? === two)
            }
        }
    }

    func testAPageSizedInsideALayoutPassIsShownInTheSamePicture() throws {
        final class Host: NSView { var size = CGSize.zero; override func layout() { super.layout(); subviews.first?.setFrameSize(size) } }
        final class Picture: CALayer { var taken: (() -> Void)?; override func display() { taken?() } }
        try EventStage.open(.list((0 ..< 300).map { 30 + $0 % 7 * 5 }, opensAtEnd: true)) { stage in
            let view = stage.view, host = Host(frame: view.frame), picture = Picture()
            view.window?.contentView = host
            host.addSubview(view)
            view.layer?.addSublayer(picture)
            var shown: [CGFloat?] = []
            picture.taken = { shown.append(Optional(view.renderer.root)?.frame.height) }
            for height in [CGFloat](arrayLiteral: 437, 512, 371) {
                DispatchQueue.main.async { (host.size, host.needsLayout) = (CGSize(width: 300, height: height), true); picture.setNeedsDisplay() }
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
                XCTAssertEqual(view.frame.height, height)
                XCTAssertEqual(shown.last, height)
            }
            XCTAssertEqual(shown.count, 3)
        }
    }

    func testLazyRowResourcesDoNotLeaveEmptyRows() throws {
        let src = "import app\nmeta table = [\"margin\": 0.125, \"keep\": 1, \"padViewport\": true]\nstate rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for row in rows key row.k { let b = app.rowData(row.k, row.r); if b { ZStack { Text(b.t) }.frame(height: row.h).fillWidth().background(b.svc ? \"#2266cc\" : \"#cc3322\").id(\"r\\(row.k)\") } else { Spacer().frame(height: row.h).fillWidth().id(\"e\\(row.k)\") } }.rowHeight(row.h) } }.fillWidth().fillHeight()"
        var leases: [Int: (life: LoomLazyRowLifetime, revision: Int)] = [:], misses: [String] = []
        let lib = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("app.rowData", ["k", "r"], kind: .pure, access: .app, summary: "")])])
        var stepTag = "init"
        lib.implement("app.rowData") { args in
            guard let k = args[0].asInt, let revision = args[1].asInt, leases[k]?.revision == revision else {
                misses.append("\(stepTag) \(args)"); return .null
            }
            if k == 2000 && revision == 1 { return .null }
            return .record(["svc": .bool(k % 5 == 0), "t": .string(k % 5 == 0 ? "Day \(k / 5)" : "Message \(k)")])
        }
        let doc = try LoomCompiler.compile(src, libraries: lib), size = CGSize(width: 340, height: 480)
        let rows: [Value] = (0 ..< 2000).map { i in .record(["k": .int(i), "r": .int(1), "h": .double(i % 5 == 0 ? 28 : Double(36 + (i % 5) * 14))]) }
        var ctx = LoomUIContext(theme: .light, localize: { $0 }); ctx.libraries = lib
        let view = openPage(document: doc, context: ctx, initialState: ["rows": .list(rows)], frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        view.configureTable(from: doc)
        XCTAssertTrue(view.bindRowResources(prepare: { life, val in
            guard let key = life.key.asInt, case let .record(row) = val, let revision = row["r"]?.asInt else { return XCTFail() }
            leases[key] = (life, revision)
        }, retire: { life in
            if let key = life.key.asInt, leases[key]?.life === life { leases[key] = nil }
        }))
        let window = makeWindow(view); window.orderFrontRegardless(); defer { window.close() }
        _ = view.prepareScale(.init(percent: 100, backing: 1))
        view.updateNow(); flush(view); XCTAssertEqual(view.isLive, true)
        let scroll = try XCTUnwrap(firstScroll(in: view.tree)), maxY = max(0, scroll.contentSize.height - scroll.frame.height)
        func pixels(_ layer: CALayer) throws -> (red: Int, blue: Int, empty: Int, bytes: Data) {
            let buf = try LoomUITests.picture(of: layer, layer.bounds, scale: 1, bytesPerRow: Int(size.width) * 4)
            var red = 0, blue = 0, empty = 0
            for i in stride(from: 0, to: buf.count, by: 4) {
                let message = buf[i] > 180 && buf[i + 1] < 80 && buf[i + 2] < 80, service = buf[i] < 80 && buf[i + 2] > 180
                if message { red += 1 }; if service { blue += 1 }
                if i % (4 * Int(size.width)) == 40, !message, !service { empty += 1 }
            }
            return (red, blue, empty, buf)
        }
        func compare(_ step: String) throws -> Int {
            XCTAssertEqual(view.isLive, true, step)
            let rust = try pixels(XCTUnwrap(view.layer))
            let counts: [Int] = try swiftDrawing("rows-\(step)")
            let swift = (red: counts[0], blue: counts[1], bytes: try swiftPixels("rows-\(step)", count: rust.bytes.count))
            XCTAssertGreaterThan(swift.blue, 1000, step); XCTAssertGreaterThan(swift.red, 80000, step)
            XCTAssertEqual(rust.blue, swift.blue, accuracy: 200, step); XCTAssertEqual(rust.red, swift.red, accuracy: 200, step)
            XCTAssertEqual(rust.bytes.count, swift.bytes.count, step)
            XCTAssertTrue(zip(rust.bytes, swift.bytes).allSatisfy { abs(Int($0) - Int($1)) <= 1 }, step)
            return rust.empty
        }
        for (si, y) in [maxY - 260, maxY - 900, maxY - 1700, maxY - 1200, maxY - 2200, maxY - 1500, maxY - 2600, maxY - 1800].enumerated() {
            stepTag = "scroll-\(si)"; view.scroll(scroll, toOffset: max(0, min(maxY, y)), animated: false)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)); flush(view)
            XCTAssertEqual(try compare(stepTag), 0)
            let rev = si + 2
            let ops: [LoomListOp] = leases.keys.sorted().compactMap { k in
                guard k % 5 == 0 else { return nil }
                leases[k]?.revision = rev
                return .update(key: .int(k), record: .record(["k": .int(k), "r": .int(rev), "h": .double(28)]), at: k)
            }
            stepTag = "update-\(si)"; XCTAssertTrue(view.runtime.applyListOps("rows", ops)); view.updateNow(); flush(view)
            XCTAssertEqual(try compare(stepTag), 0)
        }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)); flush(view)
        XCTAssertEqual(try compare("settled"), 0)
        view.replaceTheme(.dark); flush(view)
        let at = try XCTUnwrap(view.visibleRows().first).index + 1
        func edit(_ op: LoomListOp, _ name: String, empty: Int = 0) throws {
            stepTag = name; XCTAssertTrue(view.runtime.applyListOps("rows", [op])); view.updateNow(); flush(view)
            XCTAssertEqual(try compare(name), empty, name)
        }
        try edit(.insert(at: at, record: .record(["k": .int(2000), "r": .int(1), "h": .double(28)])), "pending", empty: 28)
        XCTAssertNotNil(leases[2000]); leases[2000]?.revision = 2
        try edit(.patch(key: .int(2000), fields: ["r": .int(2)], at: at), "arrived")
        try edit(.remove(key: .int(2000), at: at), "removed")
        XCTAssertNil(leases[2000]); XCTAssertTrue(misses.isEmpty, "\(misses.count) reads without a lease: \(misses.prefix(8))")
    }

}
#endif
