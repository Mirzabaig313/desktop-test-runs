import SwiftUI
import XCTest

@testable import LiveActivityParts

/// The bar as it is drawn. The card behind it is the system's, light or dark, and the app that chose
/// the colours cannot know which.
@MainActor
final class BarPictureTests: XCTestCase {
    private static let width = 200
    private static let height = 10
    private static let scale = 4

    /// How far a point's edge is from the card, 0 to 255: the strongest difference in the rows
    /// over the bar itself, where nothing but the point is drawn.
    private func edge(pointColor: UInt32, card: Color, scheme: ColorScheme) throws -> Int {
        let bar = try XCTUnwrap(
            LiveBar(
                LiveProgress(
                    kind: .journey, value: 5, max: 10, segments: [LiveMark(at: 10, color: 0x1E88_E5FF)],
                    points: [LiveMark(at: 5, color: pointColor)])))
        let renderer = ImageRenderer(
            content: LiveBarView(bar: bar)
                .frame(width: CGFloat(Self.width), height: CGFloat(Self.height))
                .background(card)
                .environment(\.colorScheme, scheme))
        renderer.scale = CGFloat(Self.scale)
        let image = try XCTUnwrap(renderer.cgImage)
        let (columns, rows) = (image.width, image.height)
        XCTAssertEqual(columns, Self.width * Self.scale)
        var gray = [UInt8](repeating: 0, count: columns * rows)
        try gray.withUnsafeMutableBytes { bytes in
            let context = try XCTUnwrap(
                CGContext(
                    data: bytes.baseAddress, width: columns, height: rows, bitsPerComponent: 8,
                    bytesPerRow: columns, space: CGColorSpaceCreateDeviceGray(),
                    bitmapInfo: CGImageAlphaInfo.none.rawValue))
            context.draw(image, in: CGRect(x: 0, y: 0, width: columns, height: rows))
        }
        let background = Int(gray[0])
        // The bar is 6 points high in the middle of 10, so the first point and a half is above it.
        let above = gray[0..<(columns * Self.scale * 3 / 2)]
        return above.map { abs(Int($0) - background) }.max() ?? 0
    }

    func testAPointOfTheCardsOwnColourShows() throws {
        XCTAssertGreaterThan(
            try edge(pointColor: 0xFFFF_FFFF, card: .white, scheme: .light), 100, "white on light")
        XCTAssertGreaterThan(
            try edge(pointColor: 0x0000_00FF, card: .black, scheme: .dark), 100, "black on dark")
    }
}
