import AppKit
import LanternaCore

/// A file of the recent list.
struct RecentFile: Equatable {
    var url: URL
    var title: String { url.lastPathComponent }
}

/// Where the recent files are kept. The system store makes them appear in the Dock and Finder menus too.
protocol RecentStore {
    var urls: [URL] { get }
    func note(_ url: URL)
    func clear()
    /// Asks the store to read its list again; the next time the menu opens shows the result.
    func refresh()
}

extension RecentStore {
    func refresh() {}
}

/// The recent files of the core's list (`RecentTracker`): the ones the start screen and the menu share. The Dock
/// and Finder lists of the system are cleared with it.
struct HistoryRecentStore: RecentStore {
    let tracker: RecentTracker
    var urls: [URL] { RecentRules.menuFiles(tracker.entries).map { URL(fileURLWithPath: $0.path) } }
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
    static let limit = 10

    /// The entries of the menu: the store's order (newest first), without files that no longer exist.
    static func list(_ store: RecentStore, exists: (URL) -> Bool = { FileManager.default.fileExists(atPath: $0.path) }) -> [RecentFile] {
        var seen = Set<URL>()
        return store.urls.filter { exists($0) && seen.insert($0).inserted }.prefix(limit).map(RecentFile.init)
    }
}
