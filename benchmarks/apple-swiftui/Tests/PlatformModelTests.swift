import XCTest

@testable import TwinModel

/// The Platform page's plain parts: its words against the gallery's cards (`plugins/`), read as
/// text, and its rules.
final class PlatformModelTests: XCTestCase {
    private static let plugins = "crates/framebind-gallery/src/plugins"

    private func source(_ path: String) throws -> String {
        try rustSource("\(Self.plugins)/\(path)")
    }

    private func liveUpdate() throws -> String { try source("live_update/mod.rs") }

    private func first(_ pattern: String, in text: String) throws -> String {
        try XCTUnwrap(try regexMatches(pattern, in: text).first?.first, pattern)
    }

    // MARK: The cards

    func testCardsFollowTheGallerysOrder() throws {
        let screen = try rustFunction("screen", in: try source("mod.rs"))
        let cards = try regexMatches(#"(?:live_update|platform)::(\w+)_card\("#, in: screen).map { $0[0] }
        let built = PlatformStrings.builtCards.map(\.module)
        // Every card is built or stated as left out, and the built ones keep the gallery's order.
        XCTAssertEqual(cards.count, built.count + PlatformStrings.leftOutCards.count)
        XCTAssertEqual(Set(cards), Set(built + PlatformStrings.leftOutCards))
        XCTAssertEqual(cards.filter(built.contains), built)
    }

    func testCardTitlesAndHintsAreTheGallerys() throws {
        for card in PlatformStrings.builtCards {
            let path =
                card.module == "live_update" ? "live_update/mod.rs" : "platform/\(card.module).rs"
            let header = try regexMatches(
                #"card_header\("([^"]*)", "([^"]*)"\)"#, in: try source(path))
            XCTAssertEqual(header, [[card.title, card.hint]], card.module)
        }
    }

    func testButtonsAreTheGallerys() throws {
        let live = try regexMatches(
            #"(?:start_button|lock_button|button)\(\s*"([^"]*)""#, in: try liveUpdate()
        ).map { $0[0] }
        let leftOut = PlatformStrings.leftOutLiveButtons
        XCTAssertEqual(live.filter { !leftOut.contains($0) }, PlatformStrings.liveButtons)
        XCTAssertEqual(live.filter(leftOut.contains), leftOut)
        let permission = try regexMatches(
            #"button\("([^"]*)"\)"#, in: try source("platform/permission.rs")
        ).map { $0[0] }
        XCTAssertEqual(
            permission,
            [
                PlatformStrings.checkNotificationAccess, PlatformStrings.askForAccess,
                PlatformStrings.openAppSettings,
            ])
        let file = try regexMatches(#"button\("([^"]*)"\)"#, in: try source("platform/file.rs"))
        XCTAssertEqual(file, [[PlatformStrings.pick]])
    }

    // MARK: Connectivity

    private func summary(_ path: PathReading) -> NetworkSummary? { NetworkSummary.of(path) }

    func testOnlyASatisfiedPathIsOnline() {
        XCTAssertEqual(
            summary(PathReading(status: .satisfied, usesWifi: true)),
            NetworkSummary(online: true, metered: false, kind: .wifi))
        for status in [PathReading.Status.unsatisfied, .requiresConnection] {
            // What else the path says does not count without a route.
            let path = PathReading(
                status: status, isExpensive: true, isConstrained: true, usesWifi: true)
            XCTAssertEqual(summary(path), .noNetwork)
        }
        XCTAssertNil(summary(PathReading(status: .unknown, usesWifi: true)))
    }

    func testExpensiveOrConstrainedIsMetered() {
        for (expensive, constrained) in [(false, false), (true, false), (false, true), (true, true)] {
            let path = PathReading(
                status: .satisfied, isExpensive: expensive, isConstrained: constrained)
            XCTAssertEqual(summary(path)?.metered, expensive || constrained)
        }
    }

    func testKindIsTheFirstOfWifiCellularAndWired() {
        func kind(_ wifi: Bool, _ cellular: Bool, _ wired: Bool) -> NetworkKind? {
            summary(
                PathReading(
                    status: .satisfied, usesWifi: wifi, usesCellular: cellular, usesWired: wired)
            )?.kind
        }
        XCTAssertEqual(kind(true, true, true), .wifi)
        XCTAssertEqual(kind(false, true, true), .cellular)
        XCTAssertEqual(kind(false, false, true), .wired)
        XCTAssertEqual(kind(false, false, false), .other)
    }

    func testConnectivityLineIsTheGallerys() throws {
        let card = try source("platform/connectivity.rs")
        XCTAssertEqual(NetworkSummary.line(nil), try first(#"NOT_KNOWN: &str = "([^"]*)""#, in: card))
        XCTAssertTrue(card.contains(#"format!("{online}, {metered}, {}", kind_word(now.kind))"#))
        for word in ["Online", "Offline", "metered", "not metered"] {
            XCTAssertTrue(card.contains("\"\(word)\""), word)
        }
        let kinds = try regexMatches(#"(?:NetworkKind::\w+|_) => "([^"]*)""#, in: card).map { $0[0] }
        XCTAssertEqual(kinds, NetworkKind.allCases.map(\.rawValue))
        XCTAssertEqual(
            NetworkSummary.line(NetworkSummary(online: true, metered: true, kind: .cellular)),
            "Online, metered, cellular")
        XCTAssertEqual(NetworkSummary.line(.noNetwork), "Offline, not metered, none")
    }

    // MARK: Notification access

    func testPermissionWordsFollowTheDemoPlugin() throws {
        let card = try source("platform/permission.rs")
        XCTAssertTrue(card.contains(#"format!("Access: {}", state.with(access_word))"#))
        let pairs = try regexMatches(#"PermissionState::(\w+)\)\) => "([^"]*)""#, in: card)
        let words = Dictionary(uniqueKeysWithValues: pairs.map { ($0[0], $0[1]) })
        // The state of each authorization status in the demo plugin's Apple half.
        let half = try rustFunction(
            "state_of", in: try rustSource("plugins/demo/apple/src/source.rs"))
        let states = try regexMatches(#"(\d[.=\d]*) => Some\(PermissionState::(\w+)\)"#, in: half)
        XCTAssertEqual(states.map { $0[0] }, ["0", "1", "2..=4"])
        let statuses: [NotificationStatus] = [.notDetermined, .denied, .allowed]
        for (status, state) in zip(statuses, states) {
            XCTAssertEqual(NotificationStatus.word(status), words[state[1]], state[1])
        }
        XCTAssertEqual(
            NotificationStatus.word(nil), try first(#"None => "([^"]*)""#, in: card))
        XCTAssertEqual(
            NotificationStatus.word(.unknown),
            try first(#"PluginError::Missing\)\) => "([^"]*)""#, in: card))
        XCTAssertEqual(NotificationStatus.accessLine(.allowed), "Access: Granted")
    }

    func testLiveAccessLineIsTheGallerys() throws {
        XCTAssertTrue(
            try liveUpdate().contains(#""notifications {}, promotion {}, platform level {}""#))
        XCTAssertEqual(
            NotificationStatus.allowed.liveAccessLine,
            "notifications on, promotion unsupported, platform level 0")
        for status in [NotificationStatus.notDetermined, .denied, .unknown] {
            XCTAssertEqual(
                status.liveAccessLine, "notifications off, promotion unsupported, platform level 0")
        }
    }

    // MARK: The live update

    func testLiveUpdateWordsAreTheGallerys() throws {
        let card = try liveUpdate()
        let titles = try ["PROGRESS_TITLE", "JOURNEY_TITLE", "COUNTDOWN_TITLE"].map {
            try first(#"const \#($0): &str = "([^"]*)""#, in: card)
        }
        XCTAssertEqual(LiveSample.allCases.map(\.title), titles)
        XCTAssertEqual(LiveSample.text, try first(#"const SAMPLE_TEXT: &str = "([^"]*)""#, in: card))
        let locks = try regexMatches(#"LockChoice::\w+ => "([^"]*)""#, in: card).map { $0[0] }
        XCTAssertEqual(LockChoice.allCases.map(\.rawValue), locks)
        for line in [
            LiveUpdateCard.notStarted, LiveUpdateCard.starting, LiveUpdateCard.shown,
            LiveUpdateCard.notificationsOff, LiveUpdateCard.failed, LiveUpdateCard.ended,
            LiveUpdateCard.accessUnread,
        ] {
            XCTAssertTrue(card.contains("\"\(line)\""), line)
        }
    }

    func testAHiddenPostHoldsItsTitleOnly() {
        var card = LiveUpdateCard()
        XCTAssertEqual(
            card.start(.progress),
            LivePost(run: 1, title: "Sample progress", body: nil, isFirst: true))
        for lock in [LockChoice.publicTitle, .shown] {
            card.lock = lock
            XCTAssertEqual(
                card.advance(),
                LivePost(run: 1, title: "Sample progress", body: LiveSample.text, isFirst: false))
        }
    }

    func testAPostGoesFromStartingToShownToEnded() {
        var card = LiveUpdateCard()
        XCTAssertEqual(card.line, "not started")
        let post = card.start(.journey)
        XCTAssertEqual(card.line, "starting")
        XCTAssertFalse(card.answered(post, .posted))
        XCTAssertEqual(card.line, "shown, promotion unsupported")
        XCTAssertTrue(card.end())
        XCTAssertEqual(card.line, "ended")
        XCTAssertFalse(card.end())
        XCTAssertNil(card.advance())
    }

    func testAdvanceNeedsALiveUpdateWithSteps() {
        var card = LiveUpdateCard()
        XCTAssertNil(card.advance())
        _ = card.start(.countdown)
        XCTAssertNil(card.advance())
        _ = card.start(.progress)
        XCTAssertNotNil(card.advance())
    }

    func testALateAnswerChangesNothing() {
        var card = LiveUpdateCard()
        let ended = card.start(.progress)
        _ = card.end()
        XCTAssertFalse(card.answered(ended, .posted))
        XCTAssertEqual(card.line, "ended")
        _ = card.start(.journey)
        XCTAssertFalse(card.answered(ended, .failed))
        XCTAssertEqual(card.line, "starting")
        XCTAssertNotNil(card.advance())
    }

    func testARefusalEndsTheLiveUpdate() {
        for (answer, line) in [
            (PostAnswer.notAllowed, "refused: notifications off"), (.failed, "refused: failed"),
        ] {
            var card = LiveUpdateCard()
            let post = card.start(.progress)
            XCTAssertTrue(card.answered(post, answer))
            XCTAssertEqual(card.line, line)
            XCTAssertNil(card.advance())
        }
        var card = LiveUpdateCard()
        XCTAssertFalse(card.refuse())
        XCTAssertEqual(card.line, "refused: notifications off")
        _ = card.start(.progress)
        XCTAssertTrue(card.refuse())
        XCTAssertEqual(card.line, "refused: notifications off")
    }

    // MARK: The picked file

    /// Reads `bytes` with a cap of `cap`, at most `step` bytes at a time. `asked` is every room given.
    private func read(
        _ bytes: [UInt8], reportedSize: Int? = nil, cap: Int = PickedFile.maxBytes, step: Int = .max
    ) -> (content: PickedFile.Content, asked: [Int]) {
        var rest = bytes[...]
        var asked: [Int] = []
        let content = PickedFile.readCapped(reportedSize: reportedSize, cap: cap) { room in
            asked.append(room.count)
            let part = rest.prefix(min(step, room.count))
            for (index, byte) in part.enumerated() { room[index] = byte }
            rest = rest.dropFirst(part.count)
            return part.count
        }
        return (content, asked)
    }

    func testTheCapIsTheFilePickers() throws {
        let limits = try rustSource("plugins/file-picker/rust/src/limits.rs")
        func limit(_ name: String) throws -> Int? {
            let digits = try first(#"pub const \#(name): usize = ([\d_]+);"#, in: limits)
            return Int(digits.filter { $0 != "_" })
        }
        XCTAssertEqual(PickedFile.maxBytes, try limit("MAX_PICKED_FILE_BYTES"))
        XCTAssertEqual(PickedFile.maxTypeBytes, try limit("MAX_TYPE_BYTES"))
    }

    func testAFileAtTheCapIsReadWhole() {
        let file = [UInt8](repeating: 1, count: 10)
        for step in [1, 3, Int.max] {
            for size in [nil, 10, 3] {
                let content = read(file, reportedSize: size, cap: 10, step: step).content
                XCTAssertEqual(content, .whole(size: 10, sum: 10))
            }
        }
        XCTAssertEqual(read([], cap: 10).content, .whole(size: 0, sum: 0))
    }

    func testAFilePastTheCapIsTooLarge() {
        let long = [UInt8](repeating: 1, count: 1_000)
        for step in [1, 3, Int.max] {
            // A wrong reported size lets nothing through, and one byte past the cap is the last asked.
            let result = read(long, reportedSize: 5, cap: 10, step: step)
            XCTAssertEqual(result.content, .tooLarge)
            XCTAssertEqual(result.asked.first, 11)
            XCTAssertEqual(result.asked.count, step == 1 ? 11 : step == 3 ? 4 : 1)
        }
        XCTAssertEqual(read([UInt8](repeating: 1, count: 11), cap: 10).content, .tooLarge)
    }

    func testAReportedSizePastTheCapReadsNothing() {
        let result = read([1], reportedSize: 11, cap: 10)
        XCTAssertEqual(result.content, .tooLarge)
        XCTAssertEqual(result.asked, [])
    }

    func testAFileLongerThanOneChunkIsReadInParts() {
        let count = PickedFile.chunkBytes + 1
        let result = read([UInt8](repeating: 2, count: count))
        XCTAssertEqual(result.content, .whole(size: count, sum: UInt32(2 * count)))
        XCTAssertEqual(result.asked, [Int](repeating: PickedFile.chunkBytes, count: 3))
    }

    func testAFailedReadIsUnreadable() {
        for count in [-1, 12] {
            XCTAssertEqual(
                PickedFile.readCapped(reportedSize: nil, cap: 10) { _ in count }, .unreadable)
        }
    }

    /// The byte string that the gallery's and the Compose twin's sums are tested with.
    func testTheSumIsTheGallerysAndUnsigned() {
        let fixture: [UInt8] = [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF] + Array("Framebind".utf8)
        XCTAssertEqual(read(fixture, step: 4).content, .whole(size: 15, sum: 1_669))
    }

    func testTypesOutsideTheGrammarAreOctetStream() {
        XCTAssertEqual(PickedFile.shownType("Image/PNG"), "image/png")
        XCTAssertEqual(PickedFile.shownType("application/vnd.api+json"), "application/vnd.api+json")
        let long = "a/" + String(repeating: "b", count: PickedFile.maxTypeBytes - 2)
        XCTAssertEqual(PickedFile.shownType(long), long)
        for raw in [
            nil, "", "image", "image/", "/png", "image/*", "a/b/c", "text/plain; a=b", "a/é",
            "a/\u{212A}", long + "b",
        ] {
            XCTAssertEqual(PickedFile.shownType(raw), "application/octet-stream", raw ?? "nil")
        }
    }

    func testFileLinesAreTheGallerys() throws {
        let card = try source("platform/file.rs")
        for (shown, name) in [
            (FileShown.noFile, "NO_FILE"), (.tooLarge, "TOO_LARGE"), (.unreadable, "UNREADABLE"),
        ] {
            XCTAssertEqual(shown.lines, [try first(#"const \#(name): &str = "([^"]*)""#, in: card)])
        }
        XCTAssertEqual(PickedFile.shownName(""), try first(#"const NO_NAME: &str = "([^"]*)""#, in: card))
        XCTAssertEqual(PickedFile.shownName("a.txt"), "a.txt")
        let formats = try regexMatches(#"format!\("(\w+: \{\}[^"]*)""#, in: card).map { $0[0] }
        let values = ["a.txt", "text/plain", "3", "294"]
        XCTAssertEqual(formats.count, values.count)
        let want = zip(formats, values).map { format, value in
            format.replacingOccurrences(of: "{}", with: value)
        }
        XCTAssertEqual(
            FileShown.read(name: "a.txt", type: "text/plain", size: 3, sum: 294).lines, want)
    }
}
