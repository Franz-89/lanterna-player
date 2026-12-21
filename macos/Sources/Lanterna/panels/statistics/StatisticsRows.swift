import Foundation
import LanternaCore

/// The rows of the Statistics panel and the text of the report they copy. The readings come from the core
/// (`Player::statistics`); the words and the number formats are the Windows ones
/// (`windows/src/panels/statistics.rs`). A reading the player does not have shows as an em dash.
enum StatisticsRows {
    static let missing = "\u{2014}"

    /// The copy row, then one row for each reading. `stats` is `nil` before the first reading and while another file loads.
    static func make(_ stats: PlaybackStatistics?) -> [SettingsRow] {
        func yesNo(_ value: Bool) -> String { Strings.text(value ? .settingYes : .settingNo) }
        func bitrate(_ value: Double?) -> String { value.map { String(format: "%.0f kb/s", $0 / 1000) } ?? missing }
        func row(_ id: SettingsRowID, _ label: Key, _ value: String?) -> SettingsRow {
            SettingsRow(id: id, label: Strings.text(label), hint: nil, control: .info(value: value ?? missing))
        }
        var copy = SettingsRow(
            id: .statisticsCopy, label: Strings.text(.statisticsReport), hint: nil,
            control: .action(value: "", button: Strings.text(.statisticsCopy)))
        // Nothing to copy before a reading.
        copy.disabled = [stats == nil]
        return [
            copy,
            row(.statisticsSource, .statisticsSource, stats?.sourceLabel),
            row(.statisticsContainer, .statisticsContainer, stats?.container),
            row(.statisticsVideoCodec, .statisticsVideoCodec, stats?.videoCodec),
            row(.statisticsAudioCodec, .statisticsAudioCodec, stats?.audioCodec),
            row(.statisticsResolution, .statisticsResolution, stats.flatMap { s in
                s.width.flatMap { w in s.height.map { "\(w) \u{00d7} \($0)" } }
            }),
            row(.statisticsFps, .statisticsFps, stats?.fps.map { String(format: "%.3f fps", $0) }),
            row(.statisticsHdr, .statisticsHdr, stats.flatMap { s in
                s.hdr.map { hdr in
                    if hdr, let transfer = s.transfer { "\(yesNo(hdr)) (\(transfer))" } else { yesNo(hdr) }
                }
            }),
            row(.statisticsDolbyVision, .statisticsDolbyVision, stats.flatMap { s in
                s.dolbyVision.map { dv in s.dolbyVisionProfile.map { "\(yesNo(dv)) (P\($0))" } ?? yesNo(dv) }
            }),
            row(.statisticsBitrate, .statisticsBitrate, stats.map { "\(bitrate($0.videoBitrate)) / \(bitrate($0.audioBitrate))" }),
            row(.statisticsHwdec, .statisticsHwdec, stats?.hardwareDecoder.map { hardwareDecoderName($0) }),
            row(.statisticsDecoderDropped, .statisticsDecoderDropped, stats?.decoderDroppedFrames.map(String.init)),
            row(.statisticsOutputDropped, .statisticsOutputDropped, stats?.outputDroppedFrames.map(String.init)),
            row(.statisticsAvSync, .statisticsAvSync, stats?.avSyncSeconds.map { String(format: "%+.1f ms", $0 * 1000) }),
            row(.statisticsAudioOutput, .statisticsAudioOutput, stats?.audioOutput),
        ]
    }

    /// What mpv calls the decoder: `no` is software. On a Mac the hardware one is VideoToolbox, `videotoolbox` when the
    /// picture stays on the GPU and `videotoolbox-copy` when it is read back (the name is shown as mpv gives it).
    static func hardwareDecoderName(_ driver: String) -> String {
        driver == "no" ? Strings.text(.statisticsSoftware) : driver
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
