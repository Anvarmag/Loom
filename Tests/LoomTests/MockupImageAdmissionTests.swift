#if canImport(AppKit)
#if DEBUG
import AppKit
import Foundation
import LoomTools
import LoomUI
import XCTest

final class MockupImageAdmissionTests: XCTestCase {
    func testEditingThePictureChangesTheIdentityAndReloads() throws {
        let directory = try temporaryFolder()
        let fixture = directory.appendingPathComponent("sample.png")
        let name = "mockup:sample.png"
        var picture: CGImage?
        let images = LoomMockupImages(folder: LoomMockupFolder(directory: directory), fallback: nil) { _, update in
            update(picture, false)
            return LoomImageRequest {}
        }

        func show(_ width: Int?, side: Int) throws -> String {
            if let width {
                let next = try image(width)
                let bitmap = NSBitmapImageRep(cgImage: next)
                try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: fixture)
                picture = next
            } else {
                try FileManager.default.removeItem(at: fixture)
            }
            var replies = 0
            let request = images.loadImage(name, size: CGSize(width: side, height: side), scale: 2) { result, animated in
                XCTAssertFalse(animated)
                XCTAssertEqual(result?.width, width)
                replies += 1
            }
            XCTAssertEqual(replies, 1)
            XCTAssertEqual(request == nil, width == nil)
            return images.contentIdentity(name)
        }

        let first = try show(8, side: 16)
        XCTAssertNotEqual(first, name)
        XCTAssertNotEqual(try show(12, side: 64), first)
        XCTAssertEqual(try show(8, side: 64), first)
        XCTAssertEqual(try show(nil, side: 16), name)
    }

    private func image(_ width: Int) throws -> CGImage {
        try XCTUnwrap(CGContext(data: nil, width: width, height: 8, bitsPerComponent: 8, bytesPerRow: 0,
                               space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage())
    }

    func testOnlyAnImageOfTheFallbackCanBeReady() throws {
        let fallback = LoomSnapshotImages()
        let picture = try image(8)
        fallback.set(picture, for: "photo:1")
        fallback.set(picture, for: "mockup:sample.png")
        let images = LoomMockupImages(folder: LoomMockupFolder(directory: FileManager.default.temporaryDirectory), fallback: fallback) { _, _ in
            XCTFail("Checking readiness should not decode a picture")
            return LoomImageRequest {}
        }
        let ready = ["photo:1", "photo:2", "mockup:sample.png"].map {
            images.hasReadyImage($0, size: CGSize(width: 8, height: 8), scale: 2, options: LoomImageOptions())
        }
        XCTAssertEqual(ready, [true, false, false])
    }

    func testImageUsesTheInjectedDecoderAndPropagatesCancellation() throws {
        let directory = try temporaryFolder()
        let fixture = directory.appendingPathComponent("sample.png")
        try Data([0xff]).write(to: fixture)
        var decoded: URL?
        var cancelled = false
        let images = LoomMockupImages(folder: LoomMockupFolder(directory: directory), fallback: nil) { url, update in
            decoded = url
            update(nil, false)
            return LoomImageRequest { cancelled = true }
        }
        var replies = 0
        let request = try XCTUnwrap(images.loadImage("mockup:sample.png", size: CGSize(width: 16, height: 16), scale: 1) { image, more in
            XCTAssertNil(image)
            XCTAssertFalse(more)
            replies += 1
        })
        XCTAssertEqual(decoded?.standardizedFileURL, fixture.standardizedFileURL)
        XCTAssertEqual(replies, 1)
        request.cancel()
        XCTAssertTrue(cancelled)
    }
}
#endif
#endif
