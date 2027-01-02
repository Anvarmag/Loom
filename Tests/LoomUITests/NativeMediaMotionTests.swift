import AppKit
import XCTest
import LoomCoreAnimation
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeMediaMotionTests: XCTestCase {
    private var made: [String: EmptyControl] = [:]

    private func items(_ keys: [String]) -> Value {
        .list(keys.enumerated().map { .record(["k": .string($0.element), "x": .double(Double($0.offset * 24))]) })
    }

    private func view(_ transition: String = "springGrow|springShrink") throws -> LoomMacPageView {
        let view = try openPage("""
        state items = [["k": "a", "x": 0], ["k": "b", "x": 24], ["k": "c", "x": 48]]
        ZStack(alignment: .topLeading) {
            for b in items key b.k {
                Media("m:\\(b.k)").frame(width: 30, height: 30).margin(leading: b.x).transition("\(transition)").animation(duration: 0.2, curve: "easeInOut")
            }
        }
        """, width: 300, height: 40)
        view.media = { [unowned self] e, _ in
            let m = EmptyControl(layerBacked: true)
            self.made[e.image] = m
            return m
        }
        view.updateNow()
        return view
    }

    func testFirstRenderDoesNotAnimate() throws {
        _ = try view()
        let a = try XCTUnwrap(made["m:a"])
        XCTAssertNil(a.view.layer?.animation(forKey: "loom.appear"))
    }

    func testRemovedMediaShrinksAboutItsCentreThenLeaves() throws {
        let view = try view()
        let a = try XCTUnwrap(made["m:a"])
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 1)
        view.runtime.set("items", items(["b", "c"]))
        view.updateNow()
        XCTAssertTrue(a.view.superview === view, "the leaving view stays until its exit finishes")
        let layer = try XCTUnwrap(a.view.layer)
        let shrink = try XCTUnwrap(layer.animation(forKey: "loom.retireScale") as? CAKeyframeAnimation), track = try rows("loom.retireScale", layer)
        XCTAssertEqual(shrink.keyPath, "transform")
        for (moment, progress) in NativeSoftTransitionTests.stiff { XCTAssertEqual(track.at(moment), 1 - 0.8 * progress, accuracy: 0.006) }
        let to = try XCTUnwrap((shrink.values?.last as? NSValue)?.caTransform3DValue)
        let centre = CGPoint(x: 15, y: 15)
        let mapped = CGPoint(x: to.m11 * centre.x + to.m41, y: to.m22 * centre.y + to.m42)
        XCTAssertEqual(to.m11, 0.2, accuracy: 0.0001)
        XCTAssertEqual(mapped.x, centre.x, accuracy: 0.0001)
        XCTAssertEqual(mapped.y, centre.y, accuracy: 0.0001)
        XCTAssertNotNil(layer.animation(forKey: "loom.retire"))
        let deadline = Date().addingTimeInterval(5)
        while (a.view.superview != nil || layer.animation(forKey: "loom.retire") != nil) && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
        XCTAssertNil(a.view.superview)
        XCTAssertNil(layer.animation(forKey: "loom.retire"))
    }

    func testKeptMediaMovesWithTheElementAnimation() throws {
        let view = try view()
        let b = try XCTUnwrap(made["m:b"])
        let start = b.view.frame
        view.runtime.set("items", items(["b", "c"]))
        view.updateNow()
        XCTAssertNotEqual(b.view.frame.origin.x, start.origin.x)
        XCTAssertNotNil(b.view.layer?.animation(forKey: "position"))
    }

    func testInsertedMediaGrowsFromAFifthWithAFade() throws {
        let view = try view("grow|shrink")
        view.runtime.set("items", items(["a", "b", "c", "d"]))
        view.updateNow()
        let d = try XCTUnwrap(made["m:d"])
        let grow = try rows("loom.appear", d.view.layer)
        XCTAssertEqual(grow.at(0), 0.2, accuracy: 0.0001)
        XCTAssertEqual(grow.seconds, 0.2, accuracy: 0.0001)
        XCTAssertNotNil(d.view.layer?.animation(forKey: "loom.appearOpacity"))
    }

    func testMediaWithoutAnExitIsRemovedAtOnce() throws {
        let view = try view("fade")
        let a = try XCTUnwrap(made["m:a"])
        view.runtime.set("items", items(["b", "c"]))
        view.updateNow()
        XCTAssertNil(a.view.superview)
    }
}

final class HostedPagerTests: LoomUITestCase {
    private func page(_ source: String = PagerSwipeTestCase.source) throws -> LoomMacPageView {
        try shown(openPage(source, height: 330, trust: .app))
    }

    private func mediaPage(_ source: String) throws -> LoomMacPageView {
        let view = try hostedPage(source, configure: {
            $0.setFrameSize(NSSize(width: 400, height: 330))
        }, media: { _, _ in EmptyControl(layerBacked: true, followsMotion: true) })
        view.window?.orderFrontRegardless()
        return view
    }

    private func nativeLayer(_ view: LoomMacPageView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.nativeView(id: id)?.layer, id)
    }
    private func clipBox(_ layer: CALayer?, in space: CALayer?) throws -> CGRect {
        let mask = try XCTUnwrap(layer as? CAShapeLayer)
        return mask.convert(try XCTUnwrap(mask.path).boundingBox, to: space)
    }
    private func show(_ page: LoomMacPageView, at time: Double) {
        _ = page.display.advance(to: time)
        page.updateNow()
    }
    private func slideHostedPages(inner: Bool = false, outer: Int? = nil) throws {
        func clipped(_ child: String, _ radius: Int) -> String {
            "ZStack { \(child) }.fillWidth().fillHeight().cornerRadius(\(radius)).clip()"
        }
        let pages = ["a", "b"].map { name in
            let media = #"Media("\#(name)").fillWidth().fillHeight().id("\#(name)")"#
            return inner ? clipped(media, 18) : media
        }
        let pager = #"Pager(selection: page) { \#(pages[0]) \#(pages[1]) }.fillWidth().fillHeight().id("pager")"#
        let source = """
        state page = 0
        on pick(index) { page = index }
        \(outer.map { clipped(pager, $0) } ?? pager)
        """
        let view = try mediaPage(source)
        let startTime = Date().timeIntervalSince1970
        XCTAssertTrue(view.handle("pick", [.int(1)]))
        var instance = view.session.handle?.observe([.string("hitPager"), .double(200), .double(180)])
        let key = try XCTUnwrap(instance?.count())
        XCTAssertNotNil(view.session.handle?.observe([.string("slidePosition"), .int(key)]))
        let layers = try ["a", "b"].map { try nativeLayer(view, $0) }
        XCTAssertEqual(layers.map { $0.frame.minX }, [0, 400])
        show(view, at: startTime + 0.05)
        XCTAssertTrue((-400..<0).contains(layers[0].frame.minX))
        XCTAssertEqual(layers[1].frame.minX - layers[0].frame.minX, 400, accuracy: 0.001)
        for layer in layers {
            if inner { XCTAssertEqual(try clipBox(layer.mask, in: layer.superlayer).minX, layer.frame.minX, accuracy: 0.001) }
            if outer != nil { XCTAssertEqual(try clipBox(inner ? layer.mask?.mask : layer.mask, in: layer.superlayer).minX, 0, accuracy: 0.001) }
        }
        show(view, at: startTime + 0.5)
        XCTAssertEqual(layers[1].frame.minX, 0)
    }
    func testAHostedPageThatIsLayerBackedBeforeItIsPlacedFollowsTheSettleSpring() throws { try slideHostedPages() }
    func testTheClipOfAHostedPageUnderTheRoundedContainerStaysPutWhileThePageSlides() throws { try slideHostedPages(outer: 18) }
    func testAClipInsideTheSlidingPageTravelsWithThePage() throws { try slideHostedPages(inner: true) }
    func testNestedClipMasksPinOnlyTheLevelsAboveTheMovingPager() throws { try slideHostedPages(inner: true, outer: 24) }

    func testAVerticalFollowUnderTheRoundedContainerPinsTheClipWithTheRightSign() throws {
        let source = """
        state lifted = false
        on lift() { lifted = true }
        ZStack {
            Media("a").fillWidth().fillHeight().offset(y: lifted ? 60 : 0).animation(duration: 0.4, curve: "easeOut").id("a")
        }.fillWidth().fillHeight().cornerRadius(18).clip()
        """
        let view = try mediaPage(source)
        let startTime = Date().timeIntervalSince1970
        XCTAssertTrue(view.handle("lift"))
        let layer = try nativeLayer(view, "a")
        for t in [0.0, 0.1, 0.5] {
            if t > 0 { show(view, at: startTime + t) }
            let y = layer.frame.minY
            XCTAssertTrue(t == 0 ? y == 0 : t < 0.4 ? y > 0 && y < 60 : y == 60, "y = \(y) at \(t)")
            XCTAssertEqual(try clipBox(layer.mask, in: layer.superlayer).minY, 0, accuracy: 0.001)
        }
    }

    func testScrollKeysActOnTheSelectedPage() throws {
        let view = try page()
        set(view, "page", .int(1))
        let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: try XCTUnwrap(view.window).windowNumber, context: nil, characters: " ", charactersIgnoringModifiers: " ",
            isARepeat: true, keyCode: 49))
        view.routesKeys = true
        view.takeFocus()
        view.keyDown(with: event)
        show(view, at: Date().timeIntervalSince1970 + 0.5)
        XCTAssertGreaterThan(try XCTUnwrap(view.scrollView("p1")).scrollOffset.y, 0)
        XCTAssertEqual(try XCTUnwrap(view.scrollView("p0")).scrollOffset.y, 0)
    }

    func testAHiddenPageShowsTheColorsOfAThemeSetWhileHidden() throws {
        let source = """
        state page = 0
        Pager(selection: $page) {
            Text("first").id("p0")
            VStack { Text(spans: [["text": "Name: ", "color": "text"], ["text": "message"]]) }.id("p1")
        }
        """
        func pixels(_ prepare: (LoomMacPageView) -> Void) throws -> Data {
            let view = try page(source)
            prepare(view)
            view.updateNow()
            LoomLayerTransaction.flush()
            return try picture(of: XCTUnwrap(view.layer), view.bounds)
        }
        let dark = try pixels { $0.update(theme: LoomUIContext(theme: .dark, localize: { $0 })); $0.updateNow(); $0.runtime.set("page", .int(1)) }
        let expected = try pixels { $0.runtime.set("page", .int(1)); $0.updateNow(); $0.update(theme: LoomUIContext(theme: .dark, localize: { $0 })) }
        let light = try pixels { $0.runtime.set("page", .int(1)) }
        XCTAssertNotEqual(expected, light)
        XCTAssertEqual(dark, expected)
    }

    func testTheSegmentsPillFollowsThePositionAndSpringsOnTheSettle() throws {
        let view = try page()
        view.window?.orderFrontRegardless()
        let start = Date().timeIntervalSince1970 - 0.6
        func wheel(_ dx: Double, _ phase: Int, _ ms: Double) {
            let input: [Value] = [
                .int(3), .double(200), .double(180), .double(dx), .double(0),
                .int(phase), .int(0), .bool(true), .int(0), .bool(true)
            ]
            XCTAssertNotNil(view.session.pointer(input, window: CGPoint(x: 200, y: 180), flags: 0, time: start + ms / 1000))
            view.needsLayout = true
            view.updateNow()
        }
        wheel(0, 1, 0)
        wheel(-30, 4, 16)
        wheel(-100, 4, 32)
        XCTAssertEqual(view.runtime.value(of: "pos")?.asDouble ?? .nan, 0.325, accuracy: 0.0001)
        let pill = try segmentSelection(view)
        XCTAssertFalse(pill.moving, "a drag moves the pill at once")
        let slots = pill.slots
        guard slots.count >= 2 else { return XCTFail() }
        XCTAssertEqual(try XCTUnwrap(pill.frame).minX, slots[0].minX * 0.675 + slots[1].minX * 0.325, accuracy: 0.5)
        wheel(0, 8, 600)
        XCTAssertEqual(view.runtime.value(of: "page"), .int(0))
        XCTAssertTrue(try segmentSelection(view).moving, "the settle springs it to the selected tab")
        let layers = try XCTUnwrap(view.attachmentLayers(id: "tabs").first?.sublayers)
        XCTAssertTrue(layers.contains { $0.animation(forKey: "transform.translation.x") is CAKeyframeAnimation })
    }

    func testTheBinaryFormatKeepsThePagerPositionAndOnPage() throws {
        let compiled = try LoomCompiler.compile(PagerSwipeTestCase.source)
        let decoded = try Document(data: compiled.encoded())
        XCTAssertEqual(decoded, compiled)
        XCTAssertTrue(decoded.uses(.onPage) && decoded.uses(.position))
        let view = openPage(document: decoded, frame: NSRect(x: 0, y: 0, width: 400, height: 330))
        view.updateNow()
        XCTAssertTrue(view.element(id: "pager")?.isPager == true)
    }

    func testOwnsHorizontalSwipeOverARevealRowEdgeAndAnOverflowingStrip() throws {
        let source = ##"""
        state page = 0
        Pager(selection: $page) {
            VStack(spacing: 0) {
                ScrollView(.horizontal) { HStack(spacing: 0) { for i in range(10) { Rect().frame(width: 100, height: 60) } } }.frame(height: 60).fillWidth().id("strip")
                VStack(spacing: 0) { Text("row").frame(height: 60) }
                    .frame(height: 60).fillWidth().background(.card).id("row")
                    .reveal(trailing: [["id": "pin", "title": "Pin", "color": "#34c759"]]) { }
                Rect().frame(height: 60).fillWidth().id("gap")
            }
            Rect()
        }.fillWidth().fillHeight()
        """##
        let view = try page(source)
        let zone: (CGFloat) -> CGFloat = { max(22, min(80, $0 / 6)) }
        func owns(_ x: CGFloat, _ y: CGFloat) -> Bool {
            view.ownsHorizontalSwipe(atWindowPoint: view.convert(CGPoint(x: x, y: y), to: nil), edgeZone: zone)
        }
        XCTAssertTrue(view.isFlipped)
        let strip = try XCTUnwrap(view.pageRect(id: "strip"))
        let row = try XCTUnwrap(view.pageRect(id: "row"))
        let gap = try XCTUnwrap(view.pageRect(id: "gap"))
        XCTAssertTrue(owns(strip.midX, strip.midY))
        XCTAssertTrue(owns(row.minX + 10, row.midY))
        XCTAssertTrue(owns(row.maxX - 10, row.midY))
        XCTAssertFalse(owns(row.midX, row.midY))
        XCTAssertFalse(owns(gap.midX, gap.midY))
    }

    func testDetachedPagesAreHiddenFromVoiceOver() throws {
        let view = try page()
        let labels = view.accessibilityChildrenThroughScrollAreas().compactMap { ($0 as? NSAccessibilityElement)?.accessibilityLabel() }
        XCTAssertTrue(labels.contains("a0"))
        XCTAssertFalse(labels.contains("b0"))
    }

    func testOnlyADocumentWithAPagerTurnsThePagerBookkeepingOn() throws {
        XCTAssertTrue(LoomRustSession(document: try LoomCompiler.compile(PagerSwipeTestCase.source), trust: .app).hasPagers)
        let plain = try page("HStack { ScrollView(.horizontal) { HStack { for i in range(20) { Text(\"t\\(i)\").frame(width: 60) } } }.id(\"strip\") }")
        XCTAssertFalse(plain.runtime.hasPagers)
        XCTAssertFalse(try XCTUnwrap(plain.element(id: "strip")).isPager)
        XCTAssertFalse(plain.pagerBlocksSwipeBack)
        plain.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile(PagerSwipeTestCase.source))
        XCTAssertTrue(plain.runtime.hasPagers)
    }
}
