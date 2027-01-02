#if os(Windows) && LOOM_PLATFORM_SERVICES
import Foundation
import HostInput
import PlatformServices
import PlatformWindows
import XCTest
@testable import WindowsClipboard
import CLoomHost

final class CapabilityTests: XCTestCase {
    func testThePlatformUsesTheSettingsOfWindows() {
        let saved = Platform.current
        defer { Platform.install(saved) }
        WindowsPlatform.install()
        XCTAssertTrue(Platform.current.location is HostLocation)
        XCTAssertTrue(Platform.current.capturePermissions is WindowsCapturePermissions)
        for device in [PlatformCaptureDevice.audio, .video] { XCTAssertNotNil(HostCapture().access(to: device)) }
    }

    func testAPlaceKeepsOnlyWhatWindowsKnows() throws {
        let unknown = Double.nan
        var place = LoomPlace(failure: 0, latitude: 1, longitude: 2, accuracy: 3, altitude: unknown, altitude_accuracy: unknown, heading: unknown, speed: 5, time: 6)
        let fix = try XCTUnwrap(PlatformLocationFix(latitude: 1, longitude: 2, accuracy: 3, speed: 5, date: Date(timeIntervalSince1970: 6)))
        XCTAssertEqual(HostLocation.result(place), .success(fix))
        place.latitude = 91
        XCTAssertEqual(HostLocation.result(place), .failure(.unavailable))
        for (failure, error) in [(1, .denied), (3, .restricted), (4, .unavailable)] as [(UInt32, PlatformLocationError)] {
            place.failure = failure
            XCTAssertEqual(HostLocation.result(place), .failure(error))
        }
    }
}
#endif
