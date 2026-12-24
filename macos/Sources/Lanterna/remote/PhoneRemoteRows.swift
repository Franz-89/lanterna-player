import LanternaCore

/// The rows of the phone remote panel: the core's, with the picture of the QR code.
enum PhoneRemoteRows {
    static func make(address: String, code: String, qr: PhoneQr?, clients: [String]) -> [SettingsRow] {
        Strings.handOverTexts()
        let picture = qr.map { QRCode(size: Int($0.size), modules: $0.modules) }
        return phoneRemoteRows(address: address, code: code, clients: clients).map { row in
            SettingsRow(row, qr: row.id == .remoteQr ? picture : nil)
        }
    }
}
