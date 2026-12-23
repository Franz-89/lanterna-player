import LanternaCore

/// The rows of the picture information panel: the core's, one for each fact it read, in the interface language. They use
/// the same row model as the Statistics, so a long value (a file name, a lens) is cut with an ellipsis on screen while
/// the full text goes to VoiceOver as the value of the row.
enum ImageInfoRows {
    static func make(_ facts: [InfoRow]) -> [SettingsRow] {
        Strings.handOverTexts()
        return imageInfoRows(facts: facts).map { SettingsRow($0) }
    }
}
