#if os(Linux) && LOOM_PLATFORM_SERVICES
import Foundation
@testable import HostInput
import PlatformServices
import XCTest

final class HostCaptureDevicesTests: XCTestCase {
    private final class Listing {
        private let lock = NSLock()
        private var text = ""
        private var count = 0
        var reads: Int { lock.withLock { count } }
        func set(_ new: String) { lock.withLock { text = new } }
        func read() -> String { lock.withLock { count += 1; return text } }
    }

    private let queue = DispatchQueue(label: "host-capture-devices-tests")
    private let listing = Listing()

    private func devices() -> HostCaptureDevices {
        let devices = HostCaptureDevices()
        devices.listing = listing.read
        return devices
    }

    func testWithoutDevicesEveryListAndDefaultIsEmpty() {
        let devices = devices()
        XCTAssertTrue(devices.cameras(includingMuxed: true).isEmpty)
        XCTAssertTrue(devices.microphones.isEmpty)
        XCTAssertNil(devices.defaultCamera)
        XCTAssertNil(devices.defaultMicrophone)
        XCTAssertEqual(devices.audioOutputs, [])
        XCTAssertEqual(devices.defaultAudioOutputID, "")
    }

    func testCamerasAndMicrophonesCarryTheirFlagsAndOnlyAMarkedDeviceIsTheDefault() throws {
        let devices = devices()
        listing.set("camera\tc\tCamera\t\t\nmicrophone\tm\tMicrophone\t\t\noutput\to\tSpeakers\t\t259\noutput\tbad\tBroken\t\t\n")
        let camera = try XCTUnwrap(devices.cameras(includingMuxed: false).first)
        let microphone = try XCTUnwrap(devices.microphones.first)
        XCTAssertEqual([camera.uniqueID, camera.localizedName, microphone.uniqueID, microphone.localizedName], ["c", "Camera", "m", "Microphone"])
        XCTAssertTrue(camera.capturesVideo)
        XCTAssertFalse(microphone.capturesVideo)
        for device in [camera, microphone] {
            XCTAssertTrue(device.isConnected)
            XCTAssertFalse(device.isSuspended)
            XCTAssertFalse(device.capturesMuxedMedia)
        }
        XCTAssertEqual(devices.audioOutputs, [PlatformAudioOutput(id: 259, uniqueID: "o", localizedName: "Speakers")])
        XCTAssertNil(devices.defaultMicrophone)
        XCTAssertEqual(devices.defaultAudioOutputID, "")
        listing.set("microphone\tm\tMicrophone\tdefault\t\noutput\to\tSpeakers\tdefault\t259\n")
        XCTAssertEqual(devices.defaultMicrophone?.uniqueID, "m")
        XCTAssertEqual(devices.defaultAudioOutputID, "o")
    }

    func testDeviceObserversHearOnlyChangesOnTheirQueueAndNothingAfterCancellation() {
        let changed = DispatchSemaphore(value: 0), queue = queue
        listing.set("camera\ta\tA\t\t\n")
        let observation = devices().observeChanges(on: queue) {
            dispatchPrecondition(condition: .onQueue(queue))
            changed.signal()
        }
        XCTAssertEqual(changed.wait(timeout: .now() + 3.5), .timedOut)
        XCTAssertGreaterThan(listing.reads, 1)
        listing.set("camera\tb\tB\t\t\n")
        XCTAssertEqual(changed.wait(timeout: .now() + 5), .success)
        observation.cancel()
        listing.set("")
        XCTAssertEqual(changed.wait(timeout: .now() + 3.5), .timedOut)
    }

    func testPlaybackRateObserversHearChangesOnTheMainQueueAndNothingAfterCancellation() {
        let lock = NSLock()
        var asked: [[String]] = [], next = (known: "48000", changed: false)
        let devices = devices()
        devices.rates = { outputs, known in
            lock.withLock {
                asked.append([outputs, known])
                return next
            }
        }
        var event = expectation(description: "No change")
        event.isInverted = true
        let observation = devices.observeSampleRates(of: [PlatformAudioOutput(id: 259, uniqueID: "o", localizedName: "Speakers")]) {
            XCTAssertTrue(Thread.isMainThread)
            event.fulfill()
        }
        wait(for: [event], timeout: 3.5)
        event = expectation(description: "Playback rate changed")
        lock.withLock { next = ("44100", true) }
        wait(for: [event], timeout: 5)
        XCTAssertEqual(lock.withLock { Array(asked.prefix(2)) }, [["259", ""], ["259", "48000"]])
        event = expectation(description: "Nothing after cancellation")
        event.isInverted = true
        observation.cancel()
        lock.withLock { next = ("96000", true) }
        wait(for: [event], timeout: 3.5)
    }

    func testOutputsWithoutAStreamAreNotWatched() {
        var asked = 0
        let devices = devices()
        devices.rates = { _, _ in
            asked += 1
            return ("", false)
        }
        let observation = devices.observeSampleRates(of: []) { XCTFail("nothing to hear") }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 3.5))
        XCTAssertEqual(asked, 1)
        observation.cancel()
    }

    func testUnknownMicrophoneThrowsUnavailableThroughTheHostBridge() {
        XCTAssertThrowsError(try devices().startMicrophone(uniqueID: "hw:CARD=Nowhere,DEV=0", on: queue) { _ in XCTFail("refused") }) {
            XCTAssertEqual($0 as? PlatformMicrophoneError, .unavailable)
        }
    }
}
#endif
