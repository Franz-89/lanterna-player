import AudioToolbox
import CoreAudio
import CoreMedia
import Foundation
import VideoToolbox

/// Pays the one-time start-up costs of the system audio and video decoding services on background
/// threads while AppKit and libmpv start, so that mpv's own first use of them is quick.
enum Prewarm {
    static func start() {
        Thread.detachNewThread { audio() }
        Thread.detachNewThread { video() }
    }

    /// Opens (and closes) a HAL output unit on the default output device, as mpv's CoreAudio output does.
    private static func audio() {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var device = AudioDeviceID(0)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device)
        var description = AudioComponentDescription(
            componentType: kAudioUnitType_Output, componentSubType: kAudioUnitSubType_HALOutput,
            componentManufacturer: kAudioUnitManufacturer_Apple, componentFlags: 0, componentFlagsMask: 0)
        guard let component = AudioComponentFindNext(nil, &description) else { return }
        var unit: AudioComponentInstance?
        guard AudioComponentInstanceNew(component, &unit) == noErr, let unit else { return }
        AudioUnitSetProperty(
            unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &device,
            UInt32(MemoryLayout<AudioDeviceID>.size))
        AudioUnitInitialize(unit)
        AudioUnitUninitialize(unit)
        AudioComponentInstanceDispose(unit)
        Timing.mark("audioWarm")
    }

    private static let h264Sps: [UInt8] = [0x67, 0x64, 0x00, 0x28, 0xac, 0xd9, 0x40, 0x78, 0x02, 0x27, 0xe5, 0xc0, 0x44, 0x00, 0x00, 0x03, 0x00, 0x04, 0x00, 0x00, 0x03, 0x00, 0xf0, 0x3c, 0x60, 0xc6, 0x58]
    private static let h264Pps: [UInt8] = [0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0]

    private static let hevcVps: [UInt8] = [0x40, 0x01, 0x0c, 0x01, 0xff, 0xff, 0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x96, 0x95, 0x98, 0x09]
    private static let hevcSps: [UInt8] = [0x42, 0x01, 0x01, 0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x96, 0xa0, 0x01, 0xe0, 0x20, 0x02, 0x1c, 0x4d, 0x96, 0x56, 0x69, 0x24, 0xca, 0xf0, 0x16, 0xa1, 0x22, 0x01, 0x20, 0x80, 0x00, 0x00, 0x03, 0x00, 0x80, 0x00, 0x00, 0x0c, 0x04]
    private static let hevcPps: [UInt8] = [0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40]

    private static func video() {
        warmDecoder(h264: true)
        warmDecoder(h264: false)
        Timing.mark("videoWarm")
    }

    /// Creates (and drops) a hardware decoding session so that VideoToolbox's one-time setup is done
    /// before mpv asks for its first one.
    private static func warmDecoder(h264: Bool) {
        var format: CMVideoFormatDescription?
        let sets = h264 ? [h264Sps, h264Pps] : [hevcVps, hevcSps, hevcPps]
        let status = withParameterSets(sets) { pointers, sizes in
            if h264 {
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: nil, parameterSetCount: sets.count, parameterSetPointers: pointers,
                    parameterSetSizes: sizes, nalUnitHeaderLength: 4, formatDescriptionOut: &format)
            }
            return CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                allocator: nil, parameterSetCount: sets.count, parameterSetPointers: pointers,
                parameterSetSizes: sizes, nalUnitHeaderLength: 4, extensions: nil, formatDescriptionOut: &format)
        }
        guard status == noErr, let format else { return }
        let spec = [kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder as String: true] as CFDictionary
        var session: VTDecompressionSession?
        VTDecompressionSessionCreate(
            allocator: nil, formatDescription: format, decoderSpecification: spec, imageBufferAttributes: nil,
            outputCallback: nil, decompressionSessionOut: &session)
        if let session { VTDecompressionSessionInvalidate(session) }
    }

    /// Calls `body` with stable pointers to and sizes of the given byte arrays.
    private static func withParameterSets(
        _ sets: [[UInt8]], _ body: ([UnsafePointer<UInt8>], [Int]) -> OSStatus
    ) -> OSStatus {
        let pointers = sets.map { set -> UnsafeMutablePointer<UInt8> in
            let copy = UnsafeMutablePointer<UInt8>.allocate(capacity: set.count)
            copy.initialize(from: set, count: set.count)
            return copy
        }
        defer { pointers.forEach { $0.deallocate() } }
        return body(pointers.map { UnsafePointer($0) }, sets.map(\.count))
    }
}
