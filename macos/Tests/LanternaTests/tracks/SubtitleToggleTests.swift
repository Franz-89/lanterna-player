import Testing
@testable import Lanterna

/// What the C key shows after it: the same cases as the Windows toggle.
@Suite struct SubtitleToggleTests {
    private func pick(
        _ ids: [Int64], _ primary: Int64? = nil, _ secondary: Int64? = nil, last: Int64? = nil, lastSecondary: Int64? = nil
    ) -> [Int64?] {
        let result = SubtitleToggle.pick(
            ids: ids, currentPrimary: primary, currentSecondary: secondary, lastPrimary: last, lastSecondary: lastSecondary)
        return [result.primary, result.secondary]
    }

    @Test func remembersTheLastTrackAndFallsBackToTheFirst() {
        #expect(pick([]) == [nil, nil])
        #expect(pick([10, 20]) == [10, nil])
        #expect(pick([10, 20], 20, last: 10) == [nil, nil], "a track is showing: off")
        #expect(pick([10, 20], last: 20) == [20, nil], "back to the last one")
        #expect(pick([10, 20], last: 99) == [10, nil], "a vanished track")
    }

    @Test func hidesAndRestoresBothTracks() {
        #expect(pick([10, 20, 30], 10, 20) == [nil, nil])
        #expect(pick([10, 20, 30], nil, 20, last: 10) == [nil, nil], "the second alone turns both off")
        #expect(pick([10, 20, 30], last: 10, lastSecondary: 20) == [10, 20])
        #expect(pick([10, 30], last: 10, lastSecondary: 20) == [10, nil], "a vanished second track is left out")
        #expect(pick([20, 30], last: 10, lastSecondary: 20) == [30, 20], "a vanished first track keeps the second")
        #expect(pick([20], last: 10, lastSecondary: 20) == [20, nil], "the only track is not shown twice")
    }
}
