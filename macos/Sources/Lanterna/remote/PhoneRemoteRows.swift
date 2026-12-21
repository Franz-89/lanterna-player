import Foundation
import LanternaCore

/// The rows of the phone remote panel, in the order and with the texts of the Windows panel: the QR code first (so
/// it stays on screen in a small window), then the pairing link, the session code, and the connected phones with the
/// button that turns the remote off.
enum PhoneRemoteRows {
    static func make(address: String, code: String, qr: PhoneQr?, clients: [String]) -> [SettingsRow] {
        let picture = qr.map { QRCode(size: Int($0.size), modules: $0.modules) }
        return [
            SettingsRow(id: .remoteQr, label: Strings.text(.remoteScan), hint: nil, control: .info(value: ""), qr: picture),
            SettingsRow(
                id: .remoteAddress, label: Strings.text(.remoteAddress), hint: nil,
                control: .action(value: "", button: Strings.text(.remoteCopy)), detail: address),
            SettingsRow(id: .remoteCode, label: Strings.text(.remoteCode), hint: nil, control: .info(value: code)),
            SettingsRow(
                id: .remoteStop, label: Strings.text(.remoteConnectedPhones), hint: nil,
                control: .action(value: "", button: Strings.text(.remoteStop)),
                detail: clients.isEmpty ? Strings.text(.remoteNoPhones) : clients.joined(separator: "\n")),
        ]
    }
}
