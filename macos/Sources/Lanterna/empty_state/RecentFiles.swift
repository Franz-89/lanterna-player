import AppKit
import LanternaCore

/// A file or network address of the recent list.
struct RecentFile: Equatable {
    /// The path of a file, or the address as it was opened.
    var path: String
    init(path: String) { self.path = path }
    init(url: URL) { self.path = url.path }
    var title: String { SourceName.display(path) }
}

/// Where the recent files are kept. The system store makes them appear in the Dock and Finder menus too.
protocol RecentStore {
    var urls: [URL] { get }
    /// The paths of the list: `urls` as paths, plus the network addresses a store keeps.
    var sources: [String] { get }
    func note(_ url: URL)
    func clear()
    /// Asks the store to read its list again; the next time the menu opens shows the result.
    func refresh()
}

extension RecentStore {
    var sources: [String] { urls.map(\.path) }
    func refresh() {}
}

/// The recent files of the core's list (`RecentTracker`): the ones the start screen and the menu share. The Dock
/// and Finder lists of the system are cleared with it.
struct HistoryRecentStore: RecentStore {
    let tracker: RecentTracker
    var urls: [URL] { sources.filter { !SourceName.isAddress($0) }.map { URL(fileURLWithPath: $0) } }
    var sources: [String] { RecentRules.menuFiles(tracker.entries).map(\.path) }
    /// The tracker records the file itself, with its position.
    func note(_ url: URL) {}
    func clear() {
        tracker.clear()
        SystemRecentStore().clear()
    }
    func refresh() { tracker.refresh() }
}

struct SystemRecentStore: RecentStore {
    var urls: [URL] { NSDocumentController.shared.recentDocumentURLs }
    func note(_ url: URL) { NSDocumentController.shared.noteNewRecentDocumentURL(url) }
    func clear() { NSDocumentController.shared.clearRecentDocuments(nil) }
}

enum RecentFiles {
    /// Files the Recent menu lists (the core's number).
    static let limit = Int(offeredRecentMenuLimit())

    /// The entries of the menu: the store's order (newest first), without files that no longer exist.
    /// A network address has no file to look for: it stays until the list forgets it.
    static func list(_ store: RecentStore, exists: (URL) -> Bool = { FileManager.default.fileExists(atPath: $0.path) }) -> [RecentFile] {
        var seen = Set<String>()
        return store.sources
            .filter { (SourceName.isAddress($0) || exists(URL(fileURLWithPath: $0))) && seen.insert($0).inserted }
            .prefix(limit).map { RecentFile(path: $0) }
    }
}
