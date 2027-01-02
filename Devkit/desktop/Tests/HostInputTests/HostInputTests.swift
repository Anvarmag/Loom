import Foundation
import HostInput
import PlatformServices
import XCTest

final class HostInputTests: XCTestCase {
    private final class Base: PlatformInput {
        let keyboardLanguages = ["en", "ru"]
        let keyboardLanguage: String? = "ru"
        let keyboardSelectionDidChange = Notification.Name("HostInputTests.selection")
        let idleTime: TimeInterval = 0
        let hardwareClickOrKeyIdleTime: TimeInterval = 0.25
        let currentEvent: PlatformInputEvent? = nil
        let mouseLocation = CGPoint(x: 3, y: 4)
        let pressedMouseButtons = 1
        var hasMonitoringPermission = true
        var calls: [String] = []

        func requestMonitoringPermission() { calls.append("permission") }
        func latinCharacter(forKeyCode keyCode: UInt16) -> String? { "key \(keyCode)" }
        func pointerEvent(_ kind: PlatformEventKind, at point: CGPoint, in window: PlatformWindow) -> PlatformInputEvent? { nil }
        func postEvent(_ event: PlatformInputEvent, atStart: Bool) {}
        func monitorGlobalShortcuts(_ handler: @escaping (PlatformShortcutEvent) -> Void) -> PlatformObservation? { observation("global shortcuts") }
        func monitorLocalShortcuts(_ handler: @escaping (PlatformShortcutEvent, Int) -> Void) -> PlatformObservation? { observation("local shortcuts") }
        func monitorLocal(mask: UInt64, handler: @escaping (PlatformInputEvent) -> PlatformInputEvent?) -> PlatformObservation? { observation("local \(mask)") }
        func monitorGlobal(mask: UInt64, handler: @escaping (PlatformInputEvent) -> Void) -> PlatformObservation? { observation("global \(mask)") }

        private func observation(_ call: String) -> PlatformObservation {
            calls.append(call)
            return PlatformBlockObservation {}
        }
    }

    func testLanguagesOfTheHostReplaceThoseOfTheBase() {
        var languages: (all: [String], selected: String?)?
        let input = HostInput(base: Base(), idle: { 0 }, languages: { languages })
        XCTAssertEqual(input.keyboardLanguages, ["en", "ru"])
        XCTAssertEqual(input.keyboardLanguage, "ru")
        languages = (["de", "uk"], nil)
        XCTAssertEqual(input.keyboardLanguages, ["de", "uk"])
        XCTAssertNil(input.keyboardLanguage)
    }

    func testTheHostNamesItsOwnSelectionNotification() {
        let input = HostInput(base: Base(), idle: { 0 }, selectionDidChange: Notification.Name("HostInputTests.host"))
        XCTAssertEqual(input.keyboardSelectionDidChange.rawValue, "HostInputTests.host")
    }

    func testShortcutsOfTheHostGoBeforeThoseOfTheBase() {
        final class Shortcuts: DesktopShortcutMonitor {
            var works = true
            func monitorShortcuts(_ handler: @escaping (PlatformShortcutEvent) -> Void) -> PlatformObservation? { works ? PlatformBlockObservation {} : nil }
        }
        let base = Base(), shortcuts = Shortcuts()
        base.hasMonitoringPermission = false
        let input = HostInput(base: base, idle: { 0 }, shortcuts: shortcuts)
        XCTAssertTrue(input.hasMonitoringPermission)
        XCTAssertNotNil(input.monitorGlobalShortcuts { _ in })
        XCTAssertEqual(base.calls, [])
        shortcuts.works = false
        XCTAssertNotNil(input.monitorGlobalShortcuts { _ in })
        XCTAssertEqual(base.calls, ["global shortcuts"])
    }

    func testBothIdleTimesAreReadEachTime() {
        var idle: TimeInterval = 5
        let input = HostInput(base: Base()) { idle }
        XCTAssertEqual(input.idleTime, 5)
        idle = 70
        XCTAssertEqual(input.idleTime, 70)
        XCTAssertEqual(input.interactionIdleTime, 70)
    }

    func testEverythingElseComesFromTheInputUnderneath() {
        let base = Base()
        let input = HostInput(base: base) { 5 }
        XCTAssertEqual(input.keyboardLanguages, ["en", "ru"])
        XCTAssertEqual(input.keyboardLanguage, "ru")
        XCTAssertEqual(input.keyboardSelectionDidChange, base.keyboardSelectionDidChange)
        XCTAssertEqual(input.mouseLocation, CGPoint(x: 3, y: 4))
        XCTAssertEqual(input.pressedMouseButtons, 1)
        XCTAssertEqual(input.hardwareClickOrKeyIdleTime, 0.25)
        XCTAssertTrue(input.hasMonitoringPermission)
        XCTAssertEqual(input.latinCharacter(forKeyCode: 7), "key 7")
        input.requestMonitoringPermission()
        XCTAssertNotNil(input.monitorGlobalShortcuts { _ in })
        XCTAssertNotNil(input.monitorLocalShortcuts { _, _ in })
        XCTAssertNotNil(input.monitorLocal(mask: 2) { $0 })
        XCTAssertNotNil(input.monitorGlobal(mask: 4) { _ in })
        XCTAssertEqual(base.calls, ["permission", "global shortcuts", "local shortcuts", "local 2", "global 4"])
    }

    func testEveryQuestionGetsItsOwnAnswerOnce() {
        let replies = HostReplies<String>()
        var answers: [String] = []
        let first = replies.add { answers.append("first " + $0) }
        let second = replies.add { answers.append("second " + $0) }
        XCTAssertNotEqual(first, second)
        replies.answer(second, "a")
        replies.answer(second, "b")
        replies.answer(first, "c")
        XCTAssertEqual(answers, ["second a", "first c"])
    }

    func testARemovedQuestionGetsNoAnswerAndAnAnswerMayAskAgain() {
        let replies = HostReplies<Int>()
        var answers: [Int] = []
        let removed = replies.add { answers.append($0) }
        XCTAssertNotNil(replies.remove(removed))
        XCTAssertNil(replies.remove(removed))
        replies.answer(removed, 1)
        XCTAssertEqual(answers, [])
        var next: UInt32?
        let id = replies.add { value in
            answers.append(value)
            next = replies.add { answers.append($0) }
        }
        replies.answer(id, 2)
        replies.answer(id, 3)
        XCTAssertEqual(answers, [2])
        next.map { replies.answer($0, 4) }
        XCTAssertEqual(answers, [2, 4])
    }
}
