import Foundation

/// Messages for whoever runs the app from a terminal. There are no modal alerts; what the user needs
/// to see goes to the on-screen message (`OSDView`).
enum Log {
    static func error(_ message: String) {
        FileHandle.standardError.write(Data("Lanterna: \(message)\n".utf8))
    }
}
