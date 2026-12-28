enum TimeSection: Int, CaseIterable, Hashable {
    case today
    case earlierToday
    case yesterday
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

enum ListEntry: Equatable {
    case header(TimeSection)
    case row(Int)
}

struct ListSection: Identifiable, Equatable {
    let section: TimeSection
    var ids: [Int]

    var id: TimeSection { section }
}

struct ListModel {
    static let itemCount = 10_000
    static let itemCountLabel = "10,000"
    static let stepMinutes = 7
    static let firstRowMinutes = 9 * 60 + 41
    static let dayMinutes = 24 * 60
    static let todayWindowMinutes = 60

    private static let letters = Array("ABCDEFGHIJKLMNOPQRSTUVWXYZ")
    private static let initialShift = 11

    private(set) var sections: [ListSection]

    init() {
        var byTime = TimeSection.allCases.map { ListSection(section: $0, ids: []) }
        for id in 1...Self.itemCount {
            byTime[Self.timeSection(id).rawValue].ids.append(id)
        }
        sections = byTime.filter { !$0.ids.isEmpty }
    }

    static func title(_ id: Int) -> String { "Row \(id)" }

    static func subtitle(_ id: Int) -> String { "Item \(id) of \(itemCountLabel)" }

    static func initials(_ id: Int) -> String {
        let first = max(id - 1, 0) % letters.count
        return String([letters[first], letters[(first + initialShift) % letters.count]])
    }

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

    private static func age(_ id: Int) -> Int { max(id - 1, 0) * stepMinutes }

    private static func day(_ id: Int) -> Int {
        let age = age(id)
        return age <= firstRowMinutes ? 0 : 1 + (age - firstRowMinutes - 1) / dayMinutes
    }

    private static func twoDigits(_ value: Int) -> String {
        value < 10 ? "0\(value)" : "\(value)"
    }

    var entryCount: Int {
        sections.reduce(0) { $0 + 1 + $1.ids.count }
    }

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
