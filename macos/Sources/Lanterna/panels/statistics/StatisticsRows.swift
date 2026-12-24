import LanternaCore

/// The rows of the Statistics panel, which the core makes from the readings, and the text of the report they copy.
enum StatisticsRows {
    /// The copy row, then one row for each reading. `reading` is `nil` before the first one and while another file loads.
    static func make(_ reading: StatisticsReading?) -> [SettingsRow] {
        Strings.handOverTexts()
        return (reading?.rows ?? emptyStatisticsRows()).map { SettingsRow($0) }
    }

    /// The copied report: the title, then "label: value" for each reading, one a line.
    static func report(_ rows: [SettingsRow]) -> String {
        var lines = [Strings.text(.statisticsTitle)]
        for row in rows {
            if case .info(let value) = row.control { lines.append("\(row.label): \(value)") }
        }
        return lines.joined(separator: "\n") + "\n"
    }
}
