import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class ExternalGlassPressTests: XCTestCase {
    func testMatchingRootIsTheFallbackWhenNoGlassMatches() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(#"""
        ZStack {
            Rect().id("send")
            Rect().glass(radius: 6, interactive: true).id("other")
        }.id("send")
        """#))
        var visited: [Element] = []
        let target = LoomExternalGlassPress.element(id: "send", in: runtime.root) {
            visited.append($0)
            return false
        }
        XCTAssertTrue(target === runtime.root)
        XCTAssertEqual(visited.count, 2)
        XCTAssertTrue(visited.first === runtime.root)
        XCTAssertNil(LoomExternalGlassPress.element(id: "absent", in: runtime.root) { _ in
            XCTFail("A different ID should not need a layer lookup")
            return true
        })
    }

    func testFirstInteractiveOrHostedMatchWinsInTreeOrder() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(#"""
        ZStack {
            Rect().id("send")
            ZStack {
                Rect().id("send")
                Rect().glass(radius: 8, interactive: true).id("send")
            }
            Rect().id("send")
        }
        """#))
        let root = try XCTUnwrap(runtime.root)
        let nested = try XCTUnwrap(root.children.dropFirst().first)
        let hosted = try XCTUnwrap(nested.children.first)
        let interactive = try XCTUnwrap(nested.children.last)
        var probes = 0
        let first = LoomExternalGlassPress.element(id: "send", in: root) {
            probes += 1
            return $0 === hosted
        }
        XCTAssertTrue(first === hosted)
        XCTAssertEqual(probes, 2)
        probes = 0
        let second = LoomExternalGlassPress.element(id: "send", in: root) {
            probes += 1
            return $0 === root.children.last
        }
        XCTAssertTrue(second === interactive)
        XCTAssertEqual(probes, 3)
    }
}
