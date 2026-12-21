import AppKit
import CoreServices

/// What the sleep timer asks of the system once the countdown is over.
protocol Power: AnyObject {
    func sleep() throws
    func shutDown() throws
}

enum PowerError: Error {
    case refused(Int)
}

/// Puts this Mac to sleep or shuts it down with an Apple event to the login window, the way the Apple menu does.
/// It needs no administrator rights. Other apps are asked to quit in the usual way and can refuse (an unsaved
/// document): none is ever force-quit.
final class SystemPower: Power {
    /// `aevt/slep` and `aevt/shut`, the events the Apple menu sends.
    private static let sleepEvent: AEEventID = 0x736C_6570
    private static let shutDownEvent: AEEventID = 0x7368_7574
    private static let loginWindow = "com.apple.loginwindow"

    func sleep() throws { try send(Self.sleepEvent) }
    func shutDown() throws { try send(Self.shutDownEvent) }

    /// Sent without waiting for an answer: a sleeping Mac does not give one. `.canInteract` (not `.neverInteract`) so
    /// that macOS may show its first-use "allow Lanterna to control the login window" question instead of refusing.
    private func send(_ event: AEEventID) throws {
        let target = NSAppleEventDescriptor(bundleIdentifier: Self.loginWindow)
        let descriptor = NSAppleEventDescriptor(
            eventClass: AEEventClass(kCoreEventClass), eventID: event, targetDescriptor: target,
            returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
        do {
            _ = try descriptor.sendEvent(options: [.noReply, .canInteract], timeout: 10)
        } catch {
            throw PowerError.refused((error as NSError).code)
        }
    }
}
