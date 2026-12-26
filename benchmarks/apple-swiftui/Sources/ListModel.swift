// The List page's data (crates/framebind-gallery/src/list_data.rs; the Compose twin's
// ListData.kt). Plain Swift with no SwiftUI import, so `swift test` can read it.
//
// The 10,000 rows are not stored as text. A row is its number, and everything the page shows
// about it is a function of that number: its title, subtitle, initials, time and the time
// section it falls in. Nothing reads the clock, so the twin shows the gallery's rows.

/// The group a row's time falls in, the headers of the grouped list, in list order.
enum TimeSection: Int, CaseIterable, Hashable {
    /// Within the last hour.
    case today
    /// The rest of the first day.
    case earlierToday
    /// The day before the first.
    case yesterday
    /// Anything older.
    case older

    var label: String {
        switch self {
        case .today: "Today"
        case .earlierToday: "Earlier today"
        case .yesterday: "Yesterday"
        case .older: "Older"
        }
    }
}

/// One entry of the rows grouped by time: a section's header, or a row by its number.
enum ListEntry: Equatable {
    case header(TimeSection)
    case row(Int)
}

/// One time section that holds rows, and its rows' numbers in order.
struct ListSection: Identifiable, Equatable {
    let section: TimeSection
    var ids: [Int]

    var id: TimeSection { section }
}

struct ListModel {
    static let itemCount = 10_000
    /// `itemCount` as the gallery writes it in a subtitle and on the List's page row.
    static let itemCountLabel = "10,000"
    /// How many minutes older each row is than the one above it.
    static let stepMinutes = 7
    /// The first row's time, in minutes after midnight: 09:41.
    static let firstRowMinutes = 9 * 60 + 41
    static let dayMinutes = 24 * 60
    /// How far back "Today" goes, in minutes.
    static let todayWindowMinutes = 60

    private static let letters = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ")
    /// How far the second initial is from the first in the alphabet.
    private static let initialShift = 11

    /// The sections that still hold a row, in list order.
    private(set) var sections: [ListSection]

    /// Every row, grouped by time, built once when the page opens.
    init() {
        var byTime = TimeSection.allCases.map { ListSection(section: $0, ids: []) }
        for id in 1...Self.itemCount {
            byTime[Self.timeSection(id).rawValue].ids.append(id)
        }
        sections = byTime.filter { !$0.ids.isEmpty }
    }

    static func title(_ id: Int) -> String { "Row \(id)" }

    static func subtitle(_ id: Int) -> String { "Item \(id) of \(itemCountLabel)" }

    /// Two letters from the number: the first walks the alphabet, the second is 11 letters on.
    static func initials(_ id: Int) -> String {
        let first = max(id - 1, 0) % letters.count
        return String([letters[first], letters[(first + initialShift) % letters.count]])
    }

    /// The clock on the first day, then "Yesterday" and "N days ago".
    static func timeText(_ id: Int) -> String {
        switch day(id) {
        case 0:
            let minutes = firstRowMinutes - age(id)
            return "\(twoDigits(minutes / 60)):\(twoDigits(minutes % 60))"
        case 1:
            return "Yesterday"
        case let days:
            return "\(days) days ago"
        }
    }

    static func timeSection(_ id: Int) -> TimeSection {
        switch day(id) {
        case 0: age(id) < todayWindowMinutes ? .today : .earlierToday
        case 1: .yesterday
        default: .older
        }
    }

    /// How many minutes before the first row's time row `id` is.
    private static func age(_ id: Int) -> Int { max(id - 1, 0) * stepMinutes }

    /// How many days before the first row's day row `id` is: 0 for the first day.
    private static func day(_ id: Int) -> Int {
        let age = age(id)
        return age <= firstRowMinutes ? 0 : 1 + (age - firstRowMinutes - 1) / dayMinutes
    }

    private static func twoDigits(_ value: Int) -> String {
        value < 10 ? "0\(value)" : "\(value)"
    }

    /// How many entries the rows make when grouped by time: the rows and one header for each
    /// section that holds a row.
    var entryCount: Int {
        sections.reduce(0) { $0 + 1 + $1.ids.count }
    }

    /// The `index`th entry of the rows grouped by time: each section starts with its header.
    func entry(at index: Int) -> ListEntry? {
        var rest = index
        for section in sections {
            if rest == 0 { return .header(section.section) }
            rest -= 1
            if rest < section.ids.count { return .row(section.ids[rest]) }
            rest -= section.ids.count
        }
        return nil
    }

    /// Deletes row `id` and takes it out of `selection`, which the page keeps apart from the
    /// model; a section left empty goes with its header. False when there is no such row.
    @discardableResult
    mutating func delete(id: Int, selection: inout Set<Int>) -> Bool {
        guard (1...Self.itemCount).contains(id),
            let at = sections.firstIndex(where: { $0.section == Self.timeSection(id) }),
            let place = sections[at].ids.firstIndex(of: id)
        else { return false }
        sections[at].ids.remove(at: place)
        if sections[at].ids.isEmpty { sections.remove(at: at) }
        selection.remove(id)
        return true
    }
}
