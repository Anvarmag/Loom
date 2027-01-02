import XCTest
@testable import LoomCore
@testable import LoomUI

final class ControlStateTests: XCTestCase {
    func testOnlyTheCurrentBusyPeriodCanAnnounceLoadingAndDone() {
        var state = LoomBusyAnnouncement()
        guard case let .schedule(first) = state.update(busy: true, generation: 1) else { return XCTFail() }
        XCTAssertEqual(state.update(busy: false, generation: 2), .none)
        guard case let .schedule(second) = state.update(busy: true, generation: 3) else { return XCTFail() }
        XCTAssertFalse(state.beginSpeaking(first))
        XCTAssertEqual(state.update(busy: true, generation: 4), .none)
        XCTAssertEqual(state.seenGeneration, 4)
        XCTAssertTrue(state.beginSpeaking(second))
        XCTAssertEqual(state.update(busy: false, generation: 5), .done)
        XCTAssertEqual(state.update(busy: false, generation: 6), .none)
    }

    func testCubeReadsDirectionAndBoxAndClampsProgress() throws {
        let cube = try XCTUnwrap(LoomCubeState(.record([
            "direction": .string("left"), "progress": .double(1.2), "settle": .bool(true),
            "box": .list([.int(2), .int(3), .int(100), .int(80)])
        ])))
        XCTAssertEqual(cube.direction, -1)
        XCTAssertEqual(cube.box, CGRect(x: 2, y: 3, width: 100, height: 80))
        XCTAssertEqual(cube.progress, 1)
    }
}
